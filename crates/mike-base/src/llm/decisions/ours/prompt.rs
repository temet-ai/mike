use std::fmt::Write as _;

use serde_json::{Value, json};

use super::fit::middle_out;
use crate::llm::LlmError;
use crate::llm::decisions::Question;

const SYSTEM: &str = "You answer one question about a recorded coding session. The state is JSON. Answer with one word, yes or no.";
const LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const LIKELY_TOKENS: u8 = 100;

#[derive(Debug, PartialEq)]
pub enum Asks {
    YesOrNo,
    OneOf(Vec<String>),
    Level(usize),
}

pub fn by_stored_order(left: &str, right: &str) -> std::cmp::Ordering {
    left.len().cmp(&right.len()).then_with(|| left.cmp(right))
}

pub fn stored_text(value: &Value) -> String {
    let mut out = String::new();
    write_stored(value, &mut out);
    out
}

fn write_stored(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_by(|a, b| by_stored_order(a, b));
            out.push('{');
            for (at, key) in keys.into_iter().enumerate() {
                if at > 0 {
                    out.push_str(", ");
                }
                let _ = write!(out, "{}: ", Value::from(key.as_str()));
                write_stored(&map[key], out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (at, item) in items.iter().enumerate() {
                if at > 0 {
                    out.push_str(", ");
                }
                write_stored(item, out);
            }
            out.push(']');
        }
        other => {
            let _ = write!(out, "{other}");
        }
    }
}

fn words(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| stored_text(value), str::to_owned)
}

fn unsupported(why: &str) -> LlmError {
    super::super::schema_error(why.to_owned())
}

const MOST_FOR_OPTIONS: usize = 5_000;
pub const MOST_OPTIONS: usize = LETTERS.len();

fn listed(options: &[(String, String)]) -> String {
    let each = MOST_FOR_OPTIONS / options.len().max(1);
    let lines: Vec<String> = LETTERS
        .chars()
        .zip(options)
        .map(|(letter, (key, means))| format!("{letter}. {key}: {}", middle_out(means, each)))
        .collect();
    format!(
        "Options:\n{}\n\nAnswer with the letter of one option.",
        lines.join("\n")
    )
}

fn options(asked: &Value) -> Result<(String, Asks), LlmError> {
    let criteria = asked["criteria"]
        .as_object()
        .filter(|criteria| !criteria.is_empty())
        .ok_or_else(|| unsupported("a choice question has no options"))?;
    let mut keys: Vec<&String> = criteria.keys().collect();
    keys.sort_by(|a, b| by_stored_order(a, b));
    let offered: Vec<(String, String)> = keys
        .into_iter()
        .take(MOST_OPTIONS)
        .map(|key| (key.clone(), words(&criteria[key])))
        .collect();
    let text = listed(&offered);
    let keys = offered.into_iter().map(|(key, _)| key).collect();
    Ok((text, Asks::OneOf(keys)))
}

fn levels(asked: &Value) -> Result<(String, Asks), LlmError> {
    let levels: Vec<(String, String)> = asked["criteria"]
        .as_array()
        .filter(|levels| !levels.is_empty() && levels.len() <= MOST_OPTIONS)
        .ok_or_else(|| unsupported("a score question has no levels"))?
        .iter()
        .enumerate()
        .map(|(at, means)| (at.to_string(), words(means)))
        .collect();
    Ok((listed(&levels), Asks::Level(levels.len())))
}

fn yes_or_no(asked: &Value) -> String {
    let criteria = &asked["criteria"];
    if criteria.is_null() {
        return "\nAnswer yes or no.".to_owned();
    }
    format!(
        "yes: {}\nno: {}\n\nAnswer yes or no.",
        words(&criteria["true"]),
        words(&criteria["false"])
    )
}

pub fn user(state: &str, question: &Question) -> Result<(String, Asks), LlmError> {
    let asked = serde_json::to_value(question)?;
    let (tail, asks) = match asked["type"].as_str() {
        Some("noul") => (yes_or_no(&asked), Asks::YesOrNo),
        Some("choice") => options(&asked)?,
        Some("score") => levels(&asked)?,
        _ => {
            return Err(unsupported(
                "the local model cannot answer this kind of question",
            ));
        }
    };
    let instructions = words(&asked["instructions"]);
    Ok((
        format!("State:\n{state}\n\nQuestion: {instructions}\n{tail}"),
        asks,
    ))
}

pub fn request(model: &str, slot: u8, user: &str) -> Value {
    json!({
        "model": model,
        "messages": [
            {"role": "system", "content": SYSTEM},
            {"role": "user", "content": user},
        ],
        "temperature": 0,
        "max_tokens": 1,
        "logprobs": true,
        "top_logprobs": LIKELY_TOKENS,
        "cache_prompt": true,
        "id_slot": slot,
    })
}

pub fn yes_no(text: &str) -> Option<usize> {
    match text.trim().to_ascii_lowercase().as_str() {
        "yes" => Some(0),
        "no" => Some(1),
        _ => None,
    }
}

pub fn shares(token: &Value, same: impl Fn(&str) -> Option<usize>, of: usize) -> Option<Vec<f64>> {
    let likely = token["top_logprobs"].as_array()?;
    let mut shares = vec![0.0; of];
    for one in likely {
        let (Some(text), Some(logprob)) = (one["token"].as_str(), one["logprob"].as_f64()) else {
            continue;
        };
        if let Some(at) = same(text.trim()) {
            shares[at] += logprob.exp();
        }
    }
    let all: f64 = shares.iter().sum();
    (all > 0.0 && all.is_finite()).then(|| shares.iter().map(|share| share / all).collect())
}

pub fn letter(at: usize) -> Option<char> {
    LETTERS.chars().nth(at)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::llm::decisions::NoulCriteria;

    #[test]
    fn text_has_the_key_order_and_the_spaces_of_the_stored_state() {
        let state = json!({"zz": 1, "a": {"longer": [true, null], "b": "x \"y\"\n"}, "ccc": 0.5});
        assert_eq!(
            stored_text(&state),
            r#"{"a": {"b": "x \"y\"\n", "longer": [true, null]}, "zz": 1, "ccc": 0.5}"#
        );
    }

    #[test]
    fn a_yes_or_no_question_reads_as_the_corrections_were_measured() -> Result<(), LlmError> {
        let question = Question::Noul {
            instructions: "Is it done?".to_owned(),
            criteria: NoulCriteria {
                yes: "It is.".to_owned(),
                no: "It is not.".to_owned(),
            },
        };
        assert_eq!(
            user("{}", &question)?.0,
            "State:\n{}\n\nQuestion: Is it done?\nyes: It is.\nno: It is not.\n\nAnswer yes or no."
        );
        let bare = Question::NoulShaped {
            instructions: json!({"question": "Done?", "note": "n"}),
            criteria: None,
        };
        assert_eq!(
            user("{}", &bare)?.0,
            "State:\n{}\n\nQuestion: {\"note\": \"n\", \"question\": \"Done?\"}\n\nAnswer yes or no."
        );
        Ok(())
    }

    #[test]
    fn a_choice_lists_its_options_by_letter() -> Result<(), LlmError> {
        let choice = |keys: Vec<String>| Question::Choice {
            instructions: "Which?".to_owned(),
            criteria: keys
                .into_iter()
                .map(|key| (key.clone(), format!("means {key}")))
                .collect::<BTreeMap<_, _>>(),
        };
        let (text, asks) = user("{}", &choice(vec!["other".to_owned(), "new".to_owned()]))?;
        assert_eq!(
            text,
            "State:\n{}\n\nQuestion: Which?\nOptions:\nA. new: means new\nB. other: means other\n\nAnswer with the letter of one option."
        );
        assert!(matches!(asks, Asks::OneOf(keys) if keys == ["new", "other"]));
        Ok(())
    }

    #[test]
    fn a_score_lists_its_levels_and_long_options_are_shortened() -> Result<(), LlmError> {
        let score = Question::Score {
            instructions: "How much?".to_owned(),
            criteria: vec!["none".to_owned(), "all".to_owned()],
        };
        let (text, asks) = user("{}", &score)?;
        assert!(text.contains("A. 0: none\nB. 1: all"));
        assert_eq!(asks, Asks::Level(2));
        let long = Question::Choice {
            instructions: "Which?".to_owned(),
            criteria: (0..39)
                .map(|n| (format!("skill-{n}"), "words ".repeat(500)))
                .collect(),
        };
        let (text, _) = user("{}", &long)?;
        assert!(text.chars().count() < 7_000);
        Ok(())
    }
}
