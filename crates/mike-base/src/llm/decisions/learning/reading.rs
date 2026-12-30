use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use super::answer::{as_answer, fits_the_question};
use super::case::{Case, Inputs};
use super::example::axis_of;
use super::features::features_of;
use super::model::{Model, Told};
use crate::llm::decisions::{Answer, Question};

pub const THIS_QUESTION: &str = "question_key";

pub type Effective = fn(&BTreeMap<String, Answer>, &Value) -> Option<String>;

#[derive(Debug, Clone, Copy)]
pub enum Reader {
    OneAnswer,
    InItsCall(Effective),
    WholeCall(Effective),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub answer: String,
    pub confidence: f64,
    pub reaches: bool,
}

#[derive(Deserialize)]
struct Call {
    state: Value,
    questions: BTreeMap<String, Question>,
}

fn told_in_call(model: &Model, key: &str, state: &Value) -> Option<Told> {
    model.tell(&Inputs::of(&features_of(key, state))?)
}

fn key_of(ask: &Value, call: &Call) -> Option<String> {
    match ask.get(THIS_QUESTION).and_then(Value::as_str) {
        Some(key) => call.questions.contains_key(key).then(|| key.to_owned()),
        None if call.questions.len() == 1 => call.questions.keys().next().cloned(),
        None => None,
    }
}

fn whole_call(model: &Model, ask: &Value, effective: Effective) -> Option<Reading> {
    let call = Call::deserialize(ask).ok()?;
    let axis = axis_of(&key_of(ask, &call)?);
    let mut answers = BTreeMap::new();
    let mut confidence = 1.0_f64;
    for (key, question) in &call.questions {
        if axis_of(key) != axis {
            return None;
        }
        let told = told_in_call(model, key, &call.state)?;
        if !fits_the_question(model, question, &told) {
            return None;
        }
        confidence = confidence.min(told.confidence);
        answers.insert(key.clone(), as_answer(question, &told));
    }
    Some(Reading {
        answer: effective(&answers, ask)?,
        confidence,
        reaches: true,
    })
}

fn one_answer(model: &Model, case: &Case) -> Option<(Told, bool)> {
    let told = model.tell(&case.inputs)?;
    let reaches =
        case.offered.lets_live_answer(model.kind, &told) && model.reaches_the_caller(&told);
    Some((told, reaches))
}

impl Reader {
    pub(super) fn by_itself(self) -> Self {
        match self {
            Self::InItsCall(_) => Self::OneAnswer,
            other => other,
        }
    }

    pub fn read(self, model: &Model, case: &Case) -> Option<Reading> {
        match self {
            Self::OneAnswer => {
                let (told, reaches) = one_answer(model, case)?;
                Some(Reading {
                    reaches,
                    answer: told.answer,
                    confidence: told.confidence,
                })
            }
            Self::InItsCall(effective) => {
                let (told, reaches) = one_answer(model, case)?;
                Some(Reading {
                    reaches,
                    answer: case.beside.as_ref()?.with_the_fit(&told, effective)?,
                    confidence: told.confidence,
                })
            }
            Self::WholeCall(effective) => whole_call(model, case.ask.as_ref()?, effective),
        }
    }

    pub(super) fn applied(self, model: &Model, case: &Case) -> Option<String> {
        if let Self::InItsCall(effective) = self {
            let call = case.beside.as_ref()?;
            let told = model.tell(&case.inputs)?;
            if !case.offered.lets_live_answer(model.kind, &told) {
                return None;
            }
            if model.decides(&told) {
                return call.with_the_fit(&told, effective);
            }
            return call
                .as_it_was(effective)
                .filter(|before| Some(before) == case.incumbent.as_ref());
        }
        let read = self.read(model, case)?;
        if read.reaches && read.confidence >= model.decides_from {
            Some(read.answer)
        } else {
            case.incumbent.clone()
        }
    }

    pub fn decided(self, model: &Model, case: &Case) -> Option<String> {
        self.read(model, case)
            .filter(|read| read.reaches && read.confidence >= model.decides_from)
            .map(|read| read.answer)
    }
}
