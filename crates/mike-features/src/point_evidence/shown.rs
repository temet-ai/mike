use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{Map, Value};
use uuid::Uuid;

use super::asked;
use super::blind::Opened;
use super::private::clean_facts;

const NUMBERED_BY: [&str; 3] = ["turn_id", "request_id", "step"];

#[derive(Debug, Clone, Serialize)]
pub struct Session {
    pub id: Uuid,
    pub name: String,
    pub project: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AskedQuestion {
    pub key: String,
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub instructions: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Choice {
    pub answer: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Shown {
    pub number: i64,
    pub point: String,
    pub label: &'static str,
    pub drawn_at: DateTime<Utc>,
    pub closes_at: DateTime<Utc>,
    pub decided_at: DateTime<Utc>,
    pub session: Session,
    pub question: AskedQuestion,
    pub answers: Vec<Choice>,
    pub facts: Map<String, Value>,
    pub missing: Vec<String>,
    pub cut: Vec<String>,
}

fn is_numbered(item: &Value, number: &str) -> bool {
    NUMBERED_BY.iter().any(|name| match &item[*name] {
        Value::String(text) => text == number,
        Value::Number(given) => given.to_string() == number,
        _ => false,
    })
}

fn own_part<'a>(value: &'a Value, question_key: &str, number: &str) -> Option<&'a Value> {
    match value {
        Value::Object(items) => items.get(question_key),
        Value::Array(items) => items.iter().find(|item| is_numbered(item, number)),
        _ => None,
    }
}

pub fn about(facts: &Value, question_key: &str) -> Map<String, Value> {
    let Value::Object(facts) = facts else {
        return Map::from_iter([("facts".to_owned(), facts.clone())]);
    };
    let number = question_key.rsplit('_').next().unwrap_or(question_key);
    let mut shared = Map::new();
    let mut own = None;
    for (name, value) in facts {
        if name == question_key {
            own = Some(value);
        } else if let Some(part) = own_part(value, question_key, number) {
            own = Some(part);
        } else {
            shared.insert(name.clone(), value.clone());
        }
    }
    match own {
        None => return facts.clone(),
        Some(Value::Object(fields)) => shared.extend(fields.clone()),
        Some(value) => {
            shared.insert(question_key.to_owned(), value.clone());
        }
    }
    shared
}

fn described(opened: &Opened, value: &str) -> String {
    if let Some(meaning) = asked::meaning(&opened.point, &opened.question_key, value) {
        return meaning.to_owned();
    }
    let criteria = &opened.question["criteria"];
    let text = match value.parse::<usize>() {
        Ok(level) if criteria.is_array() => criteria[level].as_str(),
        _ => criteria[value].as_str(),
    };
    text.unwrap_or_default().to_owned()
}

fn choices(opened: &Opened) -> Vec<Choice> {
    opened
        .offered
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|offer| {
            Some(Choice {
                answer: offer["answer"].as_str()?.to_owned(),
                description: described(opened, offer["value"].as_str()?),
            })
        })
        .collect()
}

fn kind_of(question: &Value) -> &'static str {
    match question["type"].as_str() {
        Some("noul") => "yes_no",
        Some("score") => "score",
        _ => "choice",
    }
}

fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(fields) => fields.is_empty(),
        _ => false,
    }
}

pub fn shown(opened: Opened, label: &'static str) -> Shown {
    let mut facts = about(&opened.facts, &opened.question_key);
    let mut cut = opened.cut.clone();
    cut.extend(clean_facts(&mut facts));
    let mut missing = opened.missing.clone();
    missing.extend(
        facts
            .iter()
            .filter(|(_, value)| is_empty(value))
            .map(|(name, _)| name.clone()),
    );
    for names in [&mut cut, &mut missing] {
        names.sort_unstable();
        names.dedup();
    }
    facts.retain(|_, value| !is_empty(value));
    let instructions = asked::question(&opened.point, &opened.question_key)
        .or_else(|| opened.question["instructions"].as_str())
        .unwrap_or("What is the right answer?")
        .to_owned();
    Shown {
        number: opened.number,
        label,
        drawn_at: opened.drawn_at,
        closes_at: opened.closes_at,
        decided_at: opened.decided_at,
        session: Session {
            id: opened.session_uuid,
            name: opened.session_name.clone(),
            project: opened.session_project.clone(),
        },
        question: AskedQuestion {
            key: opened.question_key.clone(),
            kind: kind_of(&opened.question),
            instructions,
        },
        answers: choices(&opened),
        point: opened.point,
        facts,
        missing,
        cut,
    }
}
