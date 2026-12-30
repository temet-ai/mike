use serde::Serialize;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

pub const ORIGINS: &str = "origins";
pub const DIGEST: &str = "digest";
pub const KEPT_DAYS: i32 = 60;
const THERE: &str = "here";

#[derive(Debug, Clone, PartialEq)]
pub struct Given {
    pub origins: Value,
    pub digest: Option<String>,
    pub text: Option<Value>,
}

pub fn digest_of(state: &Value, questions: &impl Serialize) -> String {
    let questions = serde_json::to_value(questions).unwrap_or_default();
    let exact = json!({"state": state, "questions": questions}).to_string();
    hex::encode(Sha256::digest(exact))
}

pub fn digest_of_text(ask: &Value) -> Option<String> {
    Some(digest_of(ask.get("state")?, ask.get("questions")?))
}

pub fn origin_read(kind: &str, id: impl ToString, text: &str) -> Value {
    let digest = hex::encode(Sha256::digest(text));
    json!({"kind": kind, "id": id.to_string(), DIGEST: digest})
}

pub fn origin_there(kind: &str, id: impl ToString) -> Value {
    json!({"kind": kind, "id": id.to_string(), DIGEST: THERE})
}

pub fn made_from(mut ask: Value, origins: impl IntoIterator<Item = Value>) -> Value {
    ask[ORIGINS] = origins.into_iter().collect();
    ask
}

pub fn by_digest(ask: Value) -> Value {
    match digest_of_text(&ask) {
        Some(digest) => json!({ DIGEST: digest, ORIGINS: ask.get(ORIGINS) }),
        None => ask,
    }
}

fn names_what_was_read(origin: &Value) -> bool {
    let names_a_row = ["kind", "id"].iter().all(|name| {
        let named = origin.get(*name).and_then(Value::as_str);
        named.is_some_and(|named| !named.trim().is_empty())
    });
    let digest = origin.get(DIGEST);
    names_a_row && digest.is_some_and(|digest| digest.is_string() || digest.is_null())
}

impl Given {
    pub fn none() -> Self {
        Self {
            origins: json!([]),
            digest: None,
            text: None,
        }
    }

    pub fn read(ask: &Value) -> Result<Self, String> {
        let origins = ask.get(ORIGINS).and_then(Value::as_array);
        let Some(origins) =
            origins.filter(|all| !all.is_empty() && all.iter().all(names_what_was_read))
        else {
            return Err("its text does not say which rows it was made from, each with the digest of what was read".to_owned());
        };
        let origins = Value::Array(origins.clone());
        if let Some(digest) = digest_of_text(ask) {
            let mut text: Map<String, Value> = ask.as_object().cloned().unwrap_or_default();
            text.remove(ORIGINS);
            return Ok(Self {
                origins,
                digest: Some(digest),
                text: Some(Value::Object(text)),
            });
        }
        let Some(digest) = ask.get(DIGEST) else {
            return Ok(Self {
                origins,
                ..Self::none()
            });
        };
        let digest = digest.as_str().unwrap_or_default();
        if digest.len() != 64
            || !digest
                .bytes()
                .all(|one| matches!(one, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err("the digest of its state and questions cannot be read".to_owned());
        }
        Ok(Self {
            origins,
            digest: Some(digest.to_owned()),
            text: None,
        })
    }
}
