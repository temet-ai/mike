use serde_json::Value;

use crate::llm::decisions::point::Asked;

pub fn stored(answers: &Value) -> Asked {
    Asked::answered(serde_json::from_value(answers.clone()).unwrap_or_default())
}
