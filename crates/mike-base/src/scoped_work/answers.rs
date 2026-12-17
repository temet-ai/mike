use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::llm::LlmRole;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Answers {
    kept: BTreeMap<String, Vec<Value>>,
    #[serde(skip)]
    used: HashMap<String, usize>,
    #[serde(skip)]
    grown: bool,
}

pub fn fingerprint(role: LlmRole, model: &str, request: &Value) -> String {
    let mut hash = Sha256::new();
    for part in [role.label(), model, &request.to_string()] {
        hash.update(part.len().to_le_bytes());
        hash.update(part.as_bytes());
    }
    hex::encode(hash.finalize())
}

impl Answers {
    pub fn saved(stored: Option<&Value>) -> Self {
        stored
            .and_then(|value| Self::deserialize(value).ok())
            .unwrap_or_default()
    }

    pub fn next(&mut self, fingerprint: &str) -> Option<Value> {
        let used = self.used.entry(fingerprint.to_owned()).or_default();
        let answer = self.kept.get(fingerprint)?.get(*used)?.clone();
        *used += 1;
        Some(answer)
    }

    pub fn keep(&mut self, fingerprint: &str, answer: Value) {
        let answers = self.kept.entry(fingerprint.to_owned()).or_default();
        answers.push(answer);
        self.used.insert(fingerprint.to_owned(), answers.len());
        self.grown = true;
    }

    pub fn unsaved(&self) -> Option<Value> {
        self.grown.then(|| serde_json::to_value(self).ok())?
    }
}
