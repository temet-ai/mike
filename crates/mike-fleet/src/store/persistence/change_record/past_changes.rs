use std::collections::BTreeMap;
use std::ops::Range;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::store::persistence::PersistError;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct PastChange {
    pub id: i64,
    pub checkout: String,
    pub path: String,
    pub before_sha: Option<String>,
    pub after_sha: String,
    pub at: DateTime<Utc>,
}

impl crate::store::persistence::fleet_repo::FleetDb<'_> {
    pub async fn past_changes_cursor(self, machine: Uuid) -> Result<Option<i64>, PersistError> {
        crate::metrics::time_db("change_record_past_cursor", async move {
            Ok(sqlx::query_scalar(include_str!("past_changes_cursor.sql"))
                .bind(machine)
                .fetch_optional(self.background_pool())
                .await?)
        })
        .await
    }

    pub async fn past_hard_changes(
        self,
        ids: Range<i64>,
        (from, until): (DateTime<Utc>, DateTime<Utc>),
        (most, one_edit_in): (i64, i64),
        only_proven: bool,
    ) -> Result<Vec<PastChange>, PersistError> {
        crate::metrics::time_db("change_record_past_hard_changes", async move {
            Ok(sqlx::query_as(include_str!("past_hard_changes.sql"))
                .bind(ids.end)
                .bind(ids.start)
                .bind(from)
                .bind(until)
                .bind(most)
                .bind(one_edit_in)
                .bind(only_proven)
                .fetch_all(self.background_pool())
                .await?)
        })
        .await
    }

    pub async fn move_past_changes_cursor(
        self,
        machine: Uuid,
        next: Option<i64>,
    ) -> Result<(), PersistError> {
        crate::metrics::time_db("change_record_move_past_cursor", async move {
            sqlx::query(
                "UPDATE workspace.change_author_history
                    SET before_id = coalesce($2, before_id),
                        done_at = CASE WHEN $2 IS NULL THEN now() END
                  WHERE machine_uuid = $1",
            )
            .bind(machine)
            .bind(next)
            .execute(self.background_pool())
            .await?;
            Ok(())
        })
        .await
    }

    pub async fn session_families(
        self,
        sessions: &[i64],
    ) -> Result<BTreeMap<i64, String>, PersistError> {
        crate::metrics::time_db("change_record_session_families", async move {
            let rows: Vec<(i64, String)> = sqlx::query_as(
                "SELECT s.id, decisions.learning_group(s.id)
                   FROM sessions.sessions s
                  WHERE s.id = ANY($1)",
            )
            .bind(sessions)
            .fetch_all(self.background_pool())
            .await?;
            Ok(rows.into_iter().collect())
        })
        .await
    }

    pub async fn confirm_named_changes(
        self,
        consumer: &str,
        nobody: &str,
    ) -> Result<u64, PersistError> {
        crate::metrics::time_db("change_record_confirm_named", async move {
            Ok(sqlx::query(include_str!("confirm_named_changes.sql"))
                .bind(consumer)
                .bind(nobody)
                .execute(self.background_pool())
                .await?
                .rows_affected())
        })
        .await
    }
}
