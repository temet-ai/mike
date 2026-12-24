use std::collections::HashMap;

use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::PersistError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opening {
    pub turn_id: i64,
    pub opening: String,
    pub answer: Option<String>,
    pub recorded: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct Span {
    pub since: DateTime<Utc>,
    pub until: DateTime<Utc>,
    pub project_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeekCount {
    pub project_id: i64,
    pub project_path: String,
    pub weeks_ago: i64,
    pub checks: i64,
    pub finds: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FoundRow {
    pub turn_id: i64,
    pub session_id: Uuid,
    pub session_title: Option<String>,
    pub project_id: i64,
    pub project_path: String,
    pub at: DateTime<Utc>,
    pub opening: String,
    pub missing: String,
}

impl crate::store::persistence::dossier_repo::DossierDb<'_> {
    pub async fn finish_check_openings(
        self,
        session_ids: &[i64],
        closed_since: DateTime<Utc>,
        lead: &str,
    ) -> Result<Vec<Opening>, PersistError> {
        if session_ids.is_empty() {
            return Ok(Vec::new());
        }
        crate::metrics::time_db("finish_check_openings", async move {
            let rows = sqlx::query_file!(
                "src/store/persistence/finish_checks/openings.sql",
                session_ids,
                lead,
                closed_since,
            )
            .fetch_all(&self.pool)
            .await?;
            let turn_ids: Vec<i64> = rows.iter().map(|row| row.turn_id).collect();
            let mut answers = self.turn_answers(&turn_ids).await?;
            Ok(rows
                .into_iter()
                .map(|row| Opening {
                    turn_id: row.turn_id,
                    opening: row.opening,
                    answer: answers.remove(&row.turn_id),
                    recorded: row.recorded,
                })
                .collect())
        })
        .await
    }

    pub async fn turn_answers(
        self,
        turn_ids: &[i64],
    ) -> Result<HashMap<i64, String>, PersistError> {
        if turn_ids.is_empty() {
            return Ok(HashMap::new());
        }
        crate::metrics::time_db("turn_answers", async move {
            Ok(
                sqlx::query_file!("src/store/persistence/finish_checks/answers.sql", turn_ids)
                    .fetch_all(&self.pool)
                    .await?
                    .into_iter()
                    .map(|row| (row.turn_id, row.answer))
                    .collect(),
            )
        })
        .await
    }

    pub async fn write_finish_checks(
        self,
        rows: &[(i64, &'static str)],
    ) -> Result<u64, PersistError> {
        if rows.is_empty() {
            return Ok(0);
        }
        let (turn_ids, codes): (Vec<i64>, Vec<String>) = rows
            .iter()
            .map(|(turn_id, code)| (*turn_id, (*code).to_owned()))
            .unzip();
        crate::metrics::time_db("write_finish_checks", async move {
            let done = sqlx::query!(
                "UPDATE memory.turn_facts f
                    SET finish_check = x.finish_check
                   FROM unnest($1::bigint[], $2::text[]) AS x(turn_id, finish_check)
                  WHERE f.operator_turn_id = x.turn_id
                    AND f.finish_check IS DISTINCT FROM x.finish_check",
                &turn_ids,
                &codes,
            )
            .execute(&self.pool)
            .await?;
            Ok(done.rows_affected())
        })
        .await
    }

    pub async fn count_finish_checks(self, span: Span) -> Result<Vec<WeekCount>, PersistError> {
        crate::metrics::time_db("count_finish_checks", async move {
            Ok(sqlx::query_file_as!(
                WeekCount,
                "src/store/persistence/finish_checks/counts.sql",
                span.since,
                span.until,
                span.project_id,
            )
            .fetch_all(&self.pool)
            .await?)
        })
        .await
    }

    pub async fn list_finish_finds(
        self,
        span: Span,
        before_turn: Option<i64>,
        limit: i64,
    ) -> Result<Vec<FoundRow>, PersistError> {
        crate::metrics::time_db("list_finish_finds", async move {
            let mut found = sqlx::query_file_as!(
                FoundRow,
                "src/store/persistence/finish_checks/found.sql",
                span.since,
                span.until,
                span.project_id,
                before_turn,
                limit,
            )
            .fetch_all(&self.pool)
            .await?;
            let turn_ids: Vec<i64> = found.iter().map(|row| row.turn_id).collect();
            let mut answers = self.turn_answers(&turn_ids).await?;
            for row in &mut found {
                if let Some(answer) = answers.remove(&row.turn_id) {
                    row.missing = answer;
                }
            }
            Ok(found)
        })
        .await
    }
}

#[cfg(test)]
#[path = "finish_checks_tests.rs"]
mod tests;
