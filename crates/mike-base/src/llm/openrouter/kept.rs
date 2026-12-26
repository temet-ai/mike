use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

use super::CallUsage;
use crate::llm::LlmRole;
use crate::scoped_work::answers::fingerprint;
use crate::scoped_work::execution::{keep_answer, kept_answer};

pub struct WithSource<T> {
    pub source: Value,
    pub parsed: T,
}

impl<'de, T: DeserializeOwned> Deserialize<'de> for WithSource<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let source = Value::deserialize(deserializer)?;
        let parsed = T::deserialize(&source).map_err(D::Error::custom)?;
        Ok(Self { source, parsed })
    }
}

#[derive(Serialize, Deserialize)]
struct KeptVerdict {
    answer: Value,
    usage: CallUsage,
}

pub fn verdict_request(role: LlmRole, model: &str, parts: (&str, &str, &Value)) -> String {
    let (system, user, schema) = parts;
    fingerprint(
        role,
        model,
        &json!({"system": system, "user": user, "schema": schema}),
    )
}

pub fn kept_verdict<T: DeserializeOwned>(request: &str) -> Option<(T, CallUsage)> {
    let kept: KeptVerdict = serde_json::from_value(kept_answer(request)?).ok()?;
    Some((serde_json::from_value(kept.answer).ok()?, kept.usage))
}

pub fn keep_verdict<T>(request: &str, answered: &WithSource<T>, usage: &CallUsage) {
    keep_answer(request, || {
        serde_json::to_value(KeptVerdict {
            answer: answered.source.clone(),
            usage: usage.clone(),
        })
        .ok()
    });
}
