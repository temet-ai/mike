use chrono::{DateTime, Utc};
use serde::Serialize;

use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct LegacyLabelRow {
    pub turn_id: i64,
    pub outcome: Option<String>,
    pub classified_at: Option<DateTime<Utc>>,
    pub judge_model: Option<String>,
    pub judge_rubric_version: Option<String>,
    pub rationale: Option<String>,
    pub unmet_ask: Option<String>,
    pub evidence_quality: Option<String>,
    pub judge_failure_reason: Option<String>,
    pub snapshot_at: DateTime<Utc>,
}

impl PersistHandle {
    pub async fn turn_live_verdict_id(&self, turn_id: i64) -> Result<Option<i64>, PersistError> {
        crate::metrics::time_db("turn_live_verdict_id", async move {
            let id: Option<Option<i64>> = sqlx::query_scalar!(
                "SELECT live_verdict_id FROM memory.operator_turns WHERE id = $1",
                turn_id,
            )
            .fetch_optional(&self.pool)
            .await?;
            Ok(id.flatten())
        })
        .await
    }

    pub async fn legacy_label_for_turn(
        &self,
        turn_id: i64,
    ) -> Result<Option<LegacyLabelRow>, PersistError> {
        crate::metrics::time_db("legacy_label_for_turn", async move {
            Ok(sqlx::query_as!(
                LegacyLabelRow,
                "SELECT l.turn_id, tot.code AS outcome, l.classified_at, l.judge_model,
                        l.judge_rubric_version, l.rationale, l.unmet_ask, l.evidence_quality,
                        l.judge_failure_reason, l.snapshot_at
                   FROM memory.operator_turn_legacy_labels l
                   LEFT JOIN memory.turn_outcomes tot ON tot.id = l.outcome_id
                  WHERE l.turn_id = $1",
                turn_id,
            )
            .fetch_optional(&self.pool)
            .await?)
        })
        .await
    }
}
