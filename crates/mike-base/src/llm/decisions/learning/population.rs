use chrono::{DateTime, Utc};

use serde_json::{Value, json};

use super::evidence_store::Today;
use super::run_store::Asked;
use crate::llm::decisions::by_default;
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub(super) struct Opportunity {
    pub(super) item_id: i64,
    pub(super) item_key: String,
    pub(super) first_asked_at: DateTime<Utc>,
    pub(super) example_id: Option<i64>,
    pub(super) answer: Option<String>,
    pub(super) effective: Option<String>,
    pub(super) status: Option<String>,
    pub(super) group_keys: Vec<String>,
    pub(super) yes_no: bool,
}

pub(super) async fn population(
    persist: &PersistHandle,
    asked: &Asked,
    today: &Today,
    from: DateTime<Utc>,
    through: DateTime<Utc>,
) -> Result<Vec<Opportunity>, PersistError> {
    let ids: Vec<i64> = crate::metrics::time_db("learning_missing_questions", async {
        sqlx::query_scalar(include_str!("sql/missing_questions.sql"))
            .bind(&asked.point)
            .bind(&asked.variant)
            .bind(&asked.axis)
            .bind(from)
            .bind(through)
            .fetch_all(persist.pool())
            .await
    })
    .await?;
    let restored = restored_questions(persist, &asked.axis, &ids).await?;
    crate::metrics::time_db("learning_population", async {
        Ok(sqlx::query_as(include_str!("sql/population.sql"))
            .bind(&asked.point)
            .bind(&asked.variant)
            .bind(&asked.axis)
            .bind(from)
            .bind(through)
            .bind(&today.model)
            .bind(by_default::revision(&asked.point, &asked.variant, &asked.axis).is_some())
            .bind(&today.as_replayed)
            .bind(restored)
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

// Never return the conversation to SQL. The digest covers both the recorded
// state and the questions, so a changed state invalidates its options too.
pub(super) async fn restored_questions(
    persist: &PersistHandle,
    axis: &str,
    ids: &[i64],
) -> Result<Value, PersistError> {
    let mut headers = serde_json::Map::new();
    for &id in ids {
        if let Some(text) = super::hydrate::text_of(persist, id, false).await?
            && let Some(ask) = super::hydrate::about_its_question(text, axis)
        {
            headers.insert(
                id.to_string(),
                json!({
                    "question_key": ask["question_key"],
                    "questions": ask["questions"],
                }),
            );
        }
    }
    Ok(headers.into())
}
