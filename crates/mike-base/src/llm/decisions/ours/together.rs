use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::fit;
use super::prompt;
use super::routes::Corrections;
use crate::llm::LlmError;
use crate::llm::decisions::{DecisionRequest, NoulCriteria, Question, schema_error};

pub const POINT: &str = "lesson_supply";
const KINDS: [(&str, &str); 2] = [("lesson_", "Fit"), ("situation_", "Situation")];
const MOST_QUESTIONS: usize = 26;
const STATE_CHARS: usize = 5_000;
const LESSON_CHARS: usize = 1_500;

pub fn measured_as(key: &str) -> String {
    format!("together_{key}")
}

pub struct Together {
    pub keys: Vec<String>,
    user: String,
    grammar: String,
}

fn asked<'a>(request: &'a DecisionRequest, key: &str) -> Option<(&'a String, &'a NoulCriteria)> {
    match request.questions.get(key)? {
        Question::Noul {
            instructions,
            criteria,
        } => Some((instructions, criteria)),
        _ => None,
    }
}

fn shared_text(request: &DecisionRequest, ids: &[&str]) -> String {
    let texts: Vec<String> = KINDS
        .iter()
        .filter_map(|(prefix, name)| {
            ids.iter().find_map(|id| {
                let (instructions, criteria) = asked(request, &format!("{prefix}{id}"))?;
                let instructions = instructions.replace(&format!("`lessons.{id}`"), "`lessons.N`");
                Some(format!(
                    "{name}: {instructions}\nyes: {}\nno: {}",
                    criteria.yes, criteria.no
                ))
            })
        })
        .collect();
    texts.join("\n\n")
}

impl Together {
    pub fn of(point: &str, request: &DecisionRequest) -> Option<Self> {
        if point != POINT || request.questions.len() > MOST_QUESTIONS {
            return None;
        }
        let mut state = request.state.clone();
        let lessons = state.as_object_mut()?.remove("lessons")?;
        let mut ids: Vec<&str> = lessons.as_object()?.keys().map(String::as_str).collect();
        ids.sort_by(|a, b| prompt::by_stored_order(a, b));
        let mut keys = Vec::new();
        let mut lines = Vec::new();
        let mut grammar = Vec::new();
        for id in &ids {
            lines.push(format!(
                "Lesson {id}: {}",
                fit::within(&lessons[*id], LESSON_CHARS, prompt::stored_text)
            ));
            for (prefix, name) in KINDS {
                let key = format!("{prefix}{id}");
                if asked(request, &key).is_none() {
                    continue;
                }
                let letter = prompt::letter(keys.len())?;
                let space = if keys.is_empty() { "" } else { " " };
                lines.push(format!("{letter}. {name}?"));
                grammar.push(format!("\"{space}{letter} \" a"));
                keys.push(key);
            }
        }
        if keys.is_empty() || keys.len() != request.questions.len() {
            return None;
        }
        let user = format!(
            "{}\n\nState:\n{}\n\n{}\n\nAnswer every question in order: its letter, then yes or no.",
            shared_text(request, &ids),
            fit::within(&state, STATE_CHARS, prompt::stored_text),
            lines.join("\n")
        );
        Some(Self {
            keys,
            user,
            grammar: format!("root ::= {}\na ::= \"yes\" | \"no\"", grammar.join(" ")),
        })
    }

    pub fn measured_in(&self, corrections: &Corrections) -> bool {
        self.keys
            .iter()
            .all(|key| corrections.has(POINT, &measured_as(key)))
    }

    pub fn request(&self, model: &str, slot: u8) -> Value {
        let mut request = prompt::request(model, slot, &self.user);
        request["grammar"] = json!(self.grammar);
        request["max_tokens"] = json!(self.keys.len() * 6);
        request
    }

    pub fn read(&self, reply: &Value) -> Result<BTreeMap<String, f64>, LlmError> {
        let written = reply
            .pointer("/choices/0/logprobs/content")
            .and_then(Value::as_array)
            .into_iter()
            .flatten();
        let read: Vec<f64> = written
            .filter(|token| token["token"].as_str().and_then(prompt::yes_no).is_some())
            .filter_map(|token| Some(prompt::shares(token, prompt::yes_no, 2)?[0]))
            .collect();
        if read.len() != self.keys.len() {
            return Err(schema_error(format!(
                "{} answers to {} questions asked together",
                read.len(),
                self.keys.len()
            )));
        }
        Ok(self.keys.iter().cloned().zip(read).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const QWEN: &str = "qwen3-4b-decisions-2";

    fn question(id: &str) -> Question {
        Question::Noul {
            instructions: format!("Does the lesson at `lessons.{id}` fit `task`?"),
            criteria: NoulCriteria {
                yes: "It does.".to_owned(),
                no: "It does not.".to_owned(),
            },
        }
    }

    fn request() -> DecisionRequest {
        DecisionRequest {
            model: "local/small-1".to_owned(),
            state: json!({"task": "fix it", "lessons": {
                "1462": {"kind": "correction", "text": "one"},
                "77": {"kind": "preference", "text": "two"},
            }}),
            questions: ["lesson_77", "lesson_1462", "situation_1462"]
                .into_iter()
                .map(|key| {
                    let id = key.split('_').next_back().unwrap_or_default();
                    (key.to_owned(), question(id))
                })
                .collect(),
        }
    }

    fn token(text: &str, yes: f64) -> Value {
        json!({"token": text, "top_logprobs": [
            {"token": " yes", "logprob": yes.ln()},
            {"token": " no", "logprob": (1.0 - yes).ln()},
        ]})
    }

    #[test]
    fn each_lesson_stands_at_its_questions_and_the_shared_text_comes_first() {
        let asked = Together::of(POINT, &request());
        let asked = asked.as_ref();
        assert_eq!(
            asked.map(|t| t.user.as_str()),
            Some(
                "Fit: Does the lesson at `lessons.N` fit `task`?\nyes: It does.\nno: It does not.\n\n\
                 Situation: Does the lesson at `lessons.N` fit `task`?\nyes: It does.\nno: It does not.\n\n\
                 State:\n{\"task\": \"fix it\"}\n\n\
                 Lesson 77: {\"kind\": \"preference\", \"text\": \"two\"}\nA. Fit?\n\
                 Lesson 1462: {\"kind\": \"correction\", \"text\": \"one\"}\nB. Fit?\nC. Situation?\n\n\
                 Answer every question in order: its letter, then yes or no."
            )
        );
        assert_eq!(
            asked.map(|t| t.grammar.as_str()),
            Some("root ::= \"A \" a \" B \" a \" C \" a\na ::= \"yes\" | \"no\"")
        );
    }

    #[test]
    fn answers_are_read_in_the_order_of_the_questions_and_a_missing_one_is_an_error() {
        let Some(asked) = Together::of(POINT, &request()) else {
            panic!("the lessons can be asked together");
        };
        let reply = |tokens: Vec<Value>| json!({"choices": [{"logprobs": {"content": tokens}}]});
        let letter = json!({"token": "A", "top_logprobs": []});
        let read = asked.read(&reply(vec![
            letter.clone(),
            token(" yes", 0.9),
            token(" no", 0.2),
            token(" yes", 0.6),
        ]));
        let read = read.unwrap_or_default();
        for (key, yes) in [
            ("lesson_77", 0.9),
            ("lesson_1462", 0.2),
            ("situation_1462", 0.6),
        ] {
            assert!((read[key] - yes).abs() < 1e-9, "{key}: {read:?}");
        }
        assert!(
            asked
                .read(&reply(vec![letter, token(" yes", 0.9)]))
                .is_err()
        );
    }

    #[test]
    fn they_are_asked_together_only_with_numbers_measured_for_that() {
        let Some(asked) = Together::of(POINT, &request()) else {
            panic!("the lessons can be asked together");
        };
        assert!(asked.measured_in(&Corrections::of_setting("built-in", QWEN)));
        let without = r#"{"lesson_supply":{"lesson_*":{"b":0.5},"situation_*":{"b":0.5}}}"#;
        assert!(!asked.measured_in(&Corrections::of_setting(without, QWEN)));
    }

    #[test]
    fn other_points_and_questions_about_no_lesson_are_asked_one_by_one() {
        assert!(Together::of("repeats", &request()).is_none());
        let mut other = request();
        other.questions.insert("lesson_5".to_owned(), question("5"));
        assert!(Together::of(POINT, &other).is_none());
    }
}
