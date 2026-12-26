use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use crate::llm::decisions::env::{DecisionEnv, head_chars};
use crate::llm::decisions::proposal_queue::{
    self, Candidate, Decided, Place, Shown, Suggested, Verdict,
};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::cross_session::ProposalRow;

const LABEL: &str = "directive proposal";
const SOURCE: &str = "operator_directive_decision";
const OPEN: &str = "open";
pub const KIND: &str = "directive";
const TEXT_CHARS: usize = 600;

fn key_for(id: i64) -> String {
    format!("{KIND}:{id}")
}

fn question_key(id: i64) -> String {
    format!("directive_{id}")
}

fn item(row: &ProposalRow) -> Value {
    json!({
        "id": row.id,
        "directive_kind": row.proposed_kind,
        "directive_text": head_chars(&row.proposed_text, TEXT_CHARS),
        "class": row.class,
        "polarity": row.polarity,
        "scope": row.scope,
        "source": row.source,
        "evidence_count": row.evidence_count,
        "session_count": row.session_count,
        "window_days": row.window_days,
    })
}

fn candidate(row: &ProposalRow) -> Candidate {
    Candidate {
        key: key_for(row.id),
        question_key: question_key(row.id),
        label: LABEL,
        item: item(row),
    }
}

pub fn spawn_fill(env: Option<DecisionEnv>, rows: &[ProposalRow]) {
    let open = rows
        .iter()
        .filter(|row| row.status == OPEN)
        .map(candidate)
        .collect();
    proposal_queue::spawn_fill(env, open);
}

pub fn cached(env: Option<&DecisionEnv>, rows: &[ProposalRow]) -> Suggested {
    let open: Vec<Candidate> = rows
        .iter()
        .filter(|row| row.status == OPEN)
        .map(candidate)
        .collect();
    proposal_queue::cached(env, &open)
}

pub fn arrange(
    rows: &mut [ProposalRow],
    suggested: &BTreeMap<i64, f64>,
    now: DateTime<Utc>,
) -> Vec<Shown> {
    proposal_queue::arrange(rows, suggested, now, |row| Place {
        decided: row.status != OPEN,
        id: row.id,
        since: Some(row.created_at),
    })
}

pub async fn record_decision(persist: &PersistHandle, id: i64, accepted: bool) {
    let verdict = if accepted {
        Verdict::Accepted
    } else {
        Verdict::Rejected
    };
    let decided = Decided {
        kind: KIND,
        id,
        question_key: &question_key(id),
        verdict,
        label_source: SOURCE,
    };
    proposal_queue::record_operator_decision(persist, decided).await;
}

#[cfg(test)]
#[path = "cross_session_order_tests.rs"]
mod tests;
