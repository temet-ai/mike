use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

use super::CallUsage;
use super::thread_call::{Answer, Ask};
use crate::llm::LlmRole;
use crate::llm::claude::thread::Conversation;
use crate::llm::decisions::{DecisionOutcome, DecisionResponse};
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    conversation: Option<Conversation>,
}

#[derive(Serialize, Deserialize)]
struct KeptDecision {
    record_id: Option<i64>,
    response: DecisionResponse,
}

pub fn verdict_request(role: LlmRole, model: &str, ask: &Ask<'_>) -> String {
    let mut asked = json!({"system": ask.system, "user": ask.user, "schema": ask.schema});
    if let Some(continued) = ask.continued() {
        asked["continues"] = json!([continued.conversation, continued.message]);
    }
    fingerprint(role, model, &asked)
}

pub fn kept_verdict<T: DeserializeOwned>(request: &str) -> Option<Answer<T>> {
    let kept: KeptVerdict = serde_json::from_value(kept_answer(request)?).ok()?;
    Some(Answer {
        value: serde_json::from_value(kept.answer).ok()?,
        usage: kept.usage,
        conversation: kept.conversation,
    })
}

pub fn keep_verdict<T>(request: &str, answer: &Answer<WithSource<T>>) {
    keep_answer(request, || {
        serde_json::to_value(KeptVerdict {
            answer: answer.value.source.clone(),
            usage: answer.usage.clone(),
            conversation: answer.conversation.clone(),
        })
        .ok()
    });
}

pub fn kept_decision(request: &str) -> Option<DecisionOutcome> {
    let kept: KeptDecision = serde_json::from_value(kept_answer(request)?).ok()?;
    Some(DecisionOutcome {
        record_id: kept.record_id,
        result: Ok(kept.response),
    })
}

pub fn keep_decision(request: &str, outcome: &DecisionOutcome) {
    let Ok(response) = &outcome.result else {
        return;
    };
    keep_answer(request, || {
        serde_json::to_value(KeptDecision {
            record_id: outcome.record_id,
            response: response.clone(),
        })
        .ok()
    });
}
