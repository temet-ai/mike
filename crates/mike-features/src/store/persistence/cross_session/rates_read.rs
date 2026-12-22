use chrono::{DateTime, Utc};

use super::super::PersistError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RollupRef {
    pub id: i64,
    pub finished_at: DateTime<Utc>,
}

impl crate::store::persistence::steerer_repo::SteererDb<'_> {
    pub async fn rollup_as_of(
        self,
        as_of: DateTime<Utc>,
    ) -> Result<Option<RollupRef>, PersistError> {
        crate::metrics::time_db("rollup_as_of", async move {
            Ok(sqlx::query_as!(
                RollupRef,
                r#"SELECT r.id, r.finished_at AS "finished_at!" FROM eval.rollups r
                    WHERE r.finished_at IS NOT NULL AND r.finished_at <= $1
                      AND EXISTS (SELECT 1 FROM eval.rates x
                                   WHERE x.rollup_id = r.id AND x.family = 'steer_calibration')
                    ORDER BY r.finished_at DESC, r.id DESC LIMIT 1"#,
                as_of,
            )
            .fetch_optional(&self.pool)
            .await?)
        })
        .await
    }
}
