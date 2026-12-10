use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

use super::super::{PersistError, PersistHandle};

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct MilestoneMeasure {
    pub measure: String,
    pub value: f64,
    pub detail: serde_json::Value,
}

impl PersistHandle {
    pub async fn milestone_measures(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<MilestoneMeasure>, PersistError> {
        crate::metrics::time_db("milestone_measures", async move {
            Ok(sqlx::query_as::<_, MilestoneMeasure>(
                "SELECT measure, value::float8 AS value, detail
                   FROM state.milestone_measures($1, $2)",
            )
            .bind(from)
            .bind(to)
            .fetch_all(self.pool())
            .await?)
        })
        .await
    }
}
