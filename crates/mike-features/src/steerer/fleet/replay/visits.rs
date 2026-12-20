use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::steerer::checklist_point::questions::key;
use crate::steerer::checklist_point::{Criterion, Status};
use crate::steerer::verdict::SteererVerdict;
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Visit {
    pub session_id: i64,
    pub request_id: i64,
    pub turn_id: i64,
    pub verdict: Value,
    pub state: Option<Value>,
    pub answers: Option<Value>,
    pub usage: Option<Value>,
    pub latency_ms: Option<i32>,
    pub cost_usd: Option<f64>,
    pub fires: Option<bool>,
}

pub async fn load(
    ph: &PersistHandle,
    since: DateTime<Utc>,
    until: DateTime<Utc>,
) -> Result<Vec<Vec<Visit>>, PersistError> {
    let rows: Vec<Visit> = sqlx::query_as(include_str!("visits.sql"))
        .bind(since)
        .bind(until)
        .fetch_all(ph.pool())
        .await?;
    let mut sessions: BTreeMap<i64, Vec<Visit>> = BTreeMap::new();
    for row in rows {
        sessions.entry(row.session_id).or_default().push(row);
    }
    Ok(sessions.into_values().collect())
}

impl Visit {
    pub fn criteria(&self) -> Vec<Criterion> {
        let Some(asked) = self.state.as_ref().and_then(|s| s["criteria"].as_object()) else {
            return Vec::new();
        };
        (0..asked.len())
            .filter_map(|i| {
                let criterion = asked.get(&key(i))?;
                Some(Criterion {
                    text: criterion["text"].as_str()?.to_owned(),
                    inferred: false,
                    context: criterion["their_words"].as_str().map(str::to_owned),
                    so_far: None,
                })
            })
            .collect()
    }

    pub fn recorded(&self, index: usize, rule: bool) -> Option<(Status, f64)> {
        let answer = self.answers.as_ref()?.get(key(index))?;
        let choice = answer["choice"].as_str()?;
        let probability = answer["probabilities"][choice].as_f64().unwrap_or(1.0);
        Some((Status::parse(choice, rule)?, probability))
    }

    pub fn written(&self) -> Option<SteererVerdict> {
        self.state
            .is_none()
            .then(|| serde_json::from_value(self.verdict.clone()).ok())?
    }

    pub fn turn_end(&self) -> &str {
        self.state
            .as_ref()
            .and_then(|s| s["evidence"]["turn_end"].as_str())
            .unwrap_or_default()
    }

    pub fn trajectory(&self) -> &str {
        self.state
            .as_ref()
            .and_then(|s| s["evidence"]["trajectory"].as_str())
            .unwrap_or_default()
    }

    pub fn input_tokens(&self) -> i64 {
        self.usage
            .as_ref()
            .and_then(|u| u["input_tokens"].as_i64())
            .unwrap_or(0)
    }
}
