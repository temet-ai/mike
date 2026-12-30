use std::collections::BTreeMap;

use serde::{Serialize, Serializer};
use serde_json::{Value, json};

use super::fit::{self, middle_out};
use super::local::Read;
use super::prompt::{by_stored_order, stored_text};
use super::routes::Corrections;
use crate::llm::LlmError;
use crate::llm::decisions::{Answer, DecisionRequest, Question, schema_error};

const MOST_FOR_OPTIONS: usize = 5_000;

#[derive(Debug)]
struct InOrder<T>(Vec<(String, T)>);

impl<T: Serialize> Serialize for InOrder<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.0.iter().map(|(key, value)| (key, value)))
    }
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
enum Criteria {
    Named(InOrder<String>),
    Levels(Vec<String>),
}

#[derive(Debug, Serialize)]
struct Asked {
    #[serde(rename = "type")]
    kind: &'static str,
    instructions: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    criteria: Option<Criteria>,
}

#[derive(Debug, Serialize)]
pub struct Sheet {
    state: String,
    questions: InOrder<Asked>,
}

fn words(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| stored_text(value), str::to_owned)
}

fn options(criteria: &BTreeMap<String, String>) -> Criteria {
    let each = MOST_FOR_OPTIONS / criteria.len().max(1);
    let mut options: Vec<(String, String)> = criteria
        .iter()
        .map(|(key, means)| (key.clone(), middle_out(means, each)))
        .collect();
    options.sort_by(|(a, _), (b, _)| by_stored_order(a, b));
    Criteria::Named(InOrder(options))
}

fn yes_and_no(criteria: &Value) -> Criteria {
    let described = |key: &str| (key.to_owned(), words(&criteria[key]));
    Criteria::Named(InOrder(vec![described("true"), described("false")]))
}

fn asked(question: &Question) -> Result<Asked, LlmError> {
    let written = serde_json::to_value(question)?;
    let (kind, criteria) = match question {
        Question::Noul { .. } => ("noul", Some(yes_and_no(&written["criteria"]))),
        Question::Choice { criteria, .. } => ("choice", Some(options(criteria))),
        Question::Score { criteria, .. } => ("score", Some(Criteria::Levels(criteria.clone()))),
    };
    Ok(Asked {
        kind,
        instructions: words(&written["instructions"]),
        criteria,
    })
}

fn read_on() -> Asked {
    let said = |key: &str, means: &str| (key.to_owned(), means.to_owned());
    Asked {
        kind: "noul",
        instructions: "Is there more to read?".to_owned(),
        criteria: Some(Criteria::Named(InOrder(vec![
            said("true", "yes"),
            said("false", "no"),
        ]))),
    }
}

impl Sheet {
    pub fn of(request: &DecisionRequest, chars: usize) -> Result<Self, LlmError> {
        let questions = request
            .questions
            .iter()
            .map(|(key, question)| Ok((key.clone(), asked(question)?)))
            .collect::<Result<_, LlmError>>()?;
        Ok(Self {
            state: fit::within(&request.state, chars, stored_text),
            questions: InOrder(questions),
        })
    }

    pub fn pieces(&self, chars: usize) -> impl Iterator<Item = Self> {
        let ends = self.state.char_indices().map(|(at, _)| at);
        ends.step_by(chars)
            .skip(1)
            .filter(move |end| self.state.len() - end > chars / 2)
            .map(|end| Self {
                state: self.state[..end].to_owned(),
                questions: InOrder(vec![("read".to_owned(), read_on())]),
            })
    }
}

fn shares(reply: &Value) -> Option<BTreeMap<String, f64>> {
    reply["probabilities"]
        .as_object()?
        .iter()
        .map(|(option, share)| Some((option.clone(), share.as_f64()?)))
        .collect()
}

fn likeliest(shares: &BTreeMap<String, f64>) -> Option<String> {
    shares
        .iter()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(option, _)| option.clone())
}

fn answer(
    corrections: &Corrections,
    (point, key): (&str, &str),
    question: &Question,
    reply: &Value,
) -> Option<(Answer, Value)> {
    match question {
        Question::Noul { .. } => {
            let yes = reply["noul"].as_f64()?;
            let noul = corrections.yes(point, key, yes);
            let answer = Answer::Noul {
                noul,
                confidence: None,
            };
            Some((answer, json!({ "yes": yes })))
        }
        Question::Choice { .. } => {
            let read = shares(reply)?;
            let raw = json!(read);
            let probabilities = corrections.choice(point, key, read);
            let answer = Answer::Choice {
                choice: likeliest(&probabilities)?,
                probabilities,
                confidence: None,
            };
            Some((answer, raw))
        }
        Question::Score { .. } => {
            let probabilities = shares(reply)?;
            let raw = json!(probabilities);
            let score = probabilities
                .iter()
                .filter_map(|(level, share)| Some(level.parse::<f64>().ok()? * share))
                .sum();
            let answer = Answer::Score {
                score,
                probabilities,
                confidence: None,
            };
            Some((answer, raw))
        }
    }
}

pub fn read(
    corrections: &Corrections,
    point: &str,
    request: &DecisionRequest,
    reply: &Value,
) -> Result<BTreeMap<String, Read>, LlmError> {
    let mut tokens = reply["usage"]["input_tokens"]
        .as_i64()
        .and_then(|n| i32::try_from(n).ok())
        .unwrap_or(0);
    request
        .questions
        .iter()
        .map(|(key, question)| {
            let (answer, raw) = answer(corrections, (point, key), question, &reply["answers"][key])
                .ok_or_else(|| schema_error(format!("the local model left out `{key}`")))?;
            let tokens = std::mem::take(&mut tokens);
            Ok((
                key.clone(),
                Read {
                    answer,
                    raw,
                    tokens,
                },
            ))
        })
        .collect()
}

#[cfg(test)]
#[path = "sheet_tests.rs"]
mod tests;
