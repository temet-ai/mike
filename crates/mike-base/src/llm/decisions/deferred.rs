use std::time::Duration;

use chrono::{DateTime, Utc};
use serde_json::Value;

use super::DecisionRequest;
use super::record::{Applied, CallResult, DecisionContext, RecordInsert};
use super::trace::{Draft, ItemEffect};
use crate::store::persistence::{PersistError, PersistHandle};

const ATTEMPTS: u32 = 5;
const FIRST_WAIT: Duration = Duration::from_millis(500);

pub struct Unrecorded {
    pub(super) persist: PersistHandle,
    pub(super) context: DecisionContext,
    pub(super) request: DecisionRequest,
    pub(super) body: Value,
    pub(super) call: CallResult,
    pub(super) asked_at: DateTime<Utc>,
    pub(super) fail_open: bool,
    pub(super) draft: Draft,
}

impl Unrecorded {
    pub async fn record(self, composed: Value, applied: &'static str) -> Option<i64> {
        self.record_items(composed, applied, &[]).await
    }

    pub async fn record_items(
        mut self,
        composed: Value,
        applied: &'static str,
        effects: &[ItemEffect],
    ) -> Option<i64> {
        self.draft.came_to((&composed, applied), effects);
        let mark = Applied {
            composed,
            applied,
            fail_open: self.fail_open,
        };
        let record_id = self.stored(&mark).await;
        self.draft.recorded(record_id);
        self.draft.finish();
        record_id
    }

    async fn stored(&self, mark: &Applied) -> Option<i64> {
        let questions = serde_json::to_value(&self.request.questions).unwrap_or(Value::Null);
        let mut written = None;
        let mut wait = FIRST_WAIT;
        for attempt in 1..ATTEMPTS {
            match self.write(&questions, mark, &mut written).await {
                Ok(id) => return Some(id),
                Err(error) => self.retry_after(&error, attempt, &mut wait).await,
            }
        }
        let last = self.write(&questions, mark, &mut written).await;
        self.last_attempt(last, written)
    }

    async fn retry_after(&self, error: &PersistError, attempt: u32, wait: &mut Duration) {
        tracing::warn!(%error, point = self.context.point, attempt, "decisions: recording an answered decision failed; trying again");
        tokio::time::sleep(*wait).await;
        *wait *= 2;
    }

    fn last_attempt(&self, last: Result<i64, PersistError>, written: Option<i64>) -> Option<i64> {
        match last {
            Ok(id) => Some(id),
            Err(error) => {
                tracing::error!(%error, point = self.context.point, attempts = ATTEMPTS, record = ?written, "decisions: an answered decision was not recorded");
                None
            }
        }
    }

    async fn write(
        &self,
        questions: &Value,
        mark: &Applied,
        written: &mut Option<i64>,
    ) -> Result<i64, PersistError> {
        let id = match *written {
            Some(id) => id,
            None => {
                let id = self.insert(questions).await?;
                *written = Some(id);
                id
            }
        };
        super::store(&self.persist)
            .mark_decision_applied(id, mark, None)
            .await?;
        Ok(id)
    }

    async fn insert(&self, questions: &Value) -> Result<i64, PersistError> {
        let row = RecordInsert {
            context: &self.context,
            model_requested: &self.request.model,
            state: &self.request.state,
            questions,
            request_body: &self.body,
            result: &self.call,
            created_at: Some(self.asked_at),
        };
        super::store(&self.persist)
            .insert_decision_record(row)
            .await
    }
}
