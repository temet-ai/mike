use chrono::NaiveDate;
use serde::Serialize;

use super::weekly::start_of;
use crate::store::persistence::PersistError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingTurn {
    pub record_id: i64,
    pub operator_request: String,
    pub assistant_turn_end: String,
    pub operator_next_message: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LocalAnswer {
    Said { yes: bool, probability: f64 },
    Unusable { error: String },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LocalAnswerWeek {
    #[serde(skip)]
    pub point: String,
    pub answerer: String,
    pub week: NaiveDate,
    pub answered: i64,
    pub decided: i64,
    pub latency_p50_ms: Option<f64>,
    pub checked: i64,
    pub checked_right: i64,
    pub unsure: i64,
    pub unsure_right: i64,
}

impl super::DecisionStore<'_> {
    pub async fn turns_waiting_for_local_answer(
        &self,
        question: &str,
        model: &str,
        limit: i64,
    ) -> Result<Vec<WaitingTurn>, PersistError> {
        crate::metrics::time_db("turns_waiting_for_local_answer", async move {
            Ok(sqlx::query_file_as!(
                WaitingTurn,
                "src/llm/decisions/sql/local_answers_waiting.sql",
                question,
                model,
                limit
            )
            .fetch_all(self.0.pool())
            .await?)
        })
        .await
    }

    pub async fn insert_local_answer(
        &self,
        record_id: i64,
        question: &str,
        model: &str,
        answer: &LocalAnswer,
        latency_ms: i32,
    ) -> Result<(), PersistError> {
        let (yes, probability, error) = match answer {
            LocalAnswer::Said { yes, probability } => (Some(*yes), Some(*probability), None),
            LocalAnswer::Unusable { error } => (None, None, Some(error.as_str())),
        };
        crate::metrics::time_db("insert_local_answer", async move {
            sqlx::query!(
                "INSERT INTO decisions.local_answers
                     (record_id, question, model, yes, probability, latency_ms, error)
                 VALUES ($1, $2, $3, $4, $5, $6, $7)
                 ON CONFLICT (record_id, question, model) DO NOTHING",
                record_id,
                question,
                model,
                yes,
                probability,
                latency_ms,
                error,
            )
            .execute(self.0.pool())
            .await?;
            Ok(())
        })
        .await
    }

    pub async fn weekly_local_answers(
        &self,
        weeks: &[NaiveDate],
    ) -> Result<Vec<LocalAnswerWeek>, PersistError> {
        crate::metrics::time_db("decision_weekly_local_answers", async move {
            Ok(sqlx::query_file_as!(
                LocalAnswerWeek,
                "src/llm/decisions/sql/weekly_local.sql",
                start_of(weeks)
            )
            .fetch_all(self.0.pool())
            .await?)
        })
        .await
    }
}

#[cfg(test)]
#[path = "local_answers_tests.rs"]
mod tests;
