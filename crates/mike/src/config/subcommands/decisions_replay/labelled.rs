use anyhow::Result;
use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::FromRow;

use crate::store::persistence::PersistHandle;

pub(super) const SOURCE: &str = "claude_review";

const SQL: &str = "SELECT r.id AS record_id, r.created_at, r.state, r.composed, \
            r.answers, r.session_id, r.operator_turn_id, o.label, o.evidence \
       FROM decisions.outcomes o \
       JOIN decisions.records r ON r.id = o.record_id \
      WHERE r.point = $1 AND o.label_source = $2 AND o.label IN ('right', 'wrong') \
        AND r.created_at >= $3 \
        AND EXISTS (SELECT 1 FROM decisions.labels l \
                     WHERE l.record_id = r.id AND l.label_source = o.label_source) \
        AND decisions.replay_may_read_record(r.id) \
      ORDER BY r.id DESC \
      LIMIT $4";

const LEFT_OUT: &str = "SELECT count(*) \
       FROM decisions.outcomes o \
       JOIN decisions.records r ON r.id = o.record_id \
      WHERE r.point = $1 AND o.label_source = $2 AND o.label IN ('right', 'wrong') \
        AND r.created_at >= $3 \
        AND NOT decisions.replay_may_read_record(r.id)";

#[derive(Debug, Clone, FromRow)]
pub(super) struct Labelled {
    pub record_id: i64,
    pub created_at: DateTime<Utc>,
    pub state: Value,
    pub composed: Option<Value>,
    pub answers: Option<Value>,
    pub session_id: Option<i64>,
    pub operator_turn_id: Option<i64>,
    pub label: String,
    pub evidence: Value,
}

impl Labelled {
    pub(super) fn right(&self) -> bool {
        self.label == "right"
    }

    pub(super) fn evidence_str(&self, key: &str) -> Option<&str> {
        self.evidence.get(key).and_then(Value::as_str)
    }

    pub(super) fn failed_question(&self) -> Option<&str> {
        (!self.right())
            .then(|| self.evidence_str("question"))
            .flatten()
    }

    pub(super) fn expected_for(&self, question: &str) -> Option<&Value> {
        if self.failed_question() != Some(question) {
            return None;
        }
        let expected = self.evidence.get("expected")?;
        match expected {
            Value::Object(map) => map.get(question).or(Some(expected)),
            other => Some(other),
        }
    }

    pub(super) fn old_choice(&self, question: &str) -> Option<&str> {
        self.answers
            .as_ref()?
            .get(question)?
            .get("choice")
            .and_then(Value::as_str)
    }

    pub(super) fn old_noul(&self, question: &str) -> Option<f64> {
        self.answers.as_ref()?.get(question)?.get("noul")?.as_f64()
    }
}

pub(super) async fn load(
    persist: &PersistHandle,
    point: &str,
    since: DateTime<Utc>,
    limit: i64,
) -> Result<Vec<Labelled>> {
    let rows = sqlx::query_as::<_, Labelled>(SQL)
        .bind(point)
        .bind(SOURCE)
        .bind(since)
        .bind(limit)
        .fetch_all(persist.pool())
        .await?;
    let left_out: i64 = sqlx::query_scalar(LEFT_OUT)
        .bind(point)
        .bind(SOURCE)
        .bind(since)
        .fetch_one(persist.pool())
        .await?;
    if left_out > 0 {
        println!(
            "{point}: {left_out} labelled records were not read, because their text is from a session that is left out or gone, or they do not say whose it is"
        );
    }
    let right = rows.iter().filter(|r| r.right()).count();
    println!(
        "{point}: before, {right} of {} labelled records were right ({SOURCE})",
        rows.len()
    );
    Ok(rows)
}
