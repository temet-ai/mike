use serde_json::{Map, Value};

use super::EvalLabelRow;

const PROVENANCE_WITHOUT_WORDS: [&str; 10] = [
    "adjudicated",
    "audited",
    "context",
    "control",
    "eval_run_id",
    "labellers",
    "next_genuine_request_id",
    "origin",
    "relayed_by_session_uuid",
    "relayed_by_verified",
];
const SNAPSHOT_WITHOUT_WORDS: [&str; 5] = [
    "bundle_id",
    "classified_at",
    "judge_model",
    "outcome",
    "rubric_version",
];

fn only(value: Value, kept: &[&str]) -> Value {
    let Value::Object(all) = value else {
        return Value::Object(Map::new());
    };
    let kept = |(key, _): &(String, Value)| kept.contains(&key.as_str());
    Value::Object(all.into_iter().filter(kept).collect())
}

impl EvalLabelRow {
    pub fn without_words(self) -> Self {
        Self {
            evidence: None,
            note: None,
            provenance: only(self.provenance, &PROVENANCE_WITHOUT_WORDS),
            verdict_snapshot: self
                .verdict_snapshot
                .map(|snapshot| only(snapshot, &SNAPSHOT_WITHOUT_WORDS)),
            ..self
        }
    }
}
