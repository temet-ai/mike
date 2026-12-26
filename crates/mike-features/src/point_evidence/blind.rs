use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use uuid::Uuid;

use crate::store::persistence::{PersistError, PersistHandle};

pub const UNSURE: &str = "unsure";

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Reviewer {
    pub id: Uuid,
    pub name: String,
    pub project: String,
    pub last_prompt_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::FromRow)]
pub struct MayReview {
    pub is_allowed: bool,
    pub is_left_out: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Drawn {
    pub number: i64,
    pub key: Uuid,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Unanswered {
    pub number: i64,
    pub key: Uuid,
    pub point: String,
    pub session_uuid: Uuid,
    pub session_name: String,
    pub session_project: String,
    pub drawn_at: DateTime<Utc>,
    pub closes_at: DateTime<Utc>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Opened {
    pub number: i64,
    pub point: String,
    pub drawn_at: DateTime<Utc>,
    pub closes_at: DateTime<Utc>,
    pub decided_at: DateTime<Utc>,
    pub session_uuid: Uuid,
    pub session_name: String,
    pub session_project: String,
    pub question_key: String,
    pub question: Value,
    pub offered: Value,
    pub facts: Value,
    pub operator_turn_id: Option<i64>,
    pub missing: Vec<String>,
    pub cut: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct Standing {
    pub state: String,
    pub why: Option<String>,
    pub answer: Option<String>,
    pub record_id: Option<i64>,
    pub at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct Tally {
    pub point: String,
    pub drawn: i64,
    pub answered: i64,
    pub unsure: i64,
}

pub async fn reviewers(persist: &PersistHandle) -> Result<Vec<Reviewer>, PersistError> {
    crate::metrics::time_db("blind_check_reviewers", async move {
        Ok(sqlx::query_as(include_str!("sql/blind_reviewers.sql"))
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

pub async fn may_review(
    persist: &PersistHandle,
    session: Uuid,
) -> Result<Option<MayReview>, PersistError> {
    crate::metrics::time_db("blind_check_may_review", async move {
        Ok(sqlx::query_as(
            "SELECT decisions.is_a_reviewers_session(s.id) AS is_allowed,
                    eval.is_excluded(s.id, NULL) AS is_left_out
               FROM sessions.sessions s WHERE s.session_uuid = $1",
        )
        .bind(session)
        .fetch_optional(persist.pool())
        .await?)
    })
    .await
}

pub async fn was_drawn(persist: &PersistHandle, key: Uuid) -> Result<bool, PersistError> {
    crate::metrics::time_db("blind_check_was_drawn", async move {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM decisions.blind_checks WHERE key = $1)",
        )
        .bind(key)
        .fetch_one(persist.pool())
        .await?)
    })
    .await
}

pub async fn draw(
    persist: &PersistHandle,
    point: &str,
    reviewer: Uuid,
) -> Result<Option<Drawn>, PersistError> {
    crate::metrics::time_db("blind_check_draw", async move {
        Ok(sqlx::query_as(include_str!("sql/blind_draw.sql"))
            .bind(point)
            .bind(reviewer)
            .fetch_optional(persist.pool())
            .await?)
    })
    .await
}

pub async fn unanswered(persist: &PersistHandle) -> Result<Vec<Unanswered>, PersistError> {
    crate::metrics::time_db("blind_check_unanswered", async move {
        Ok(sqlx::query_as(include_str!("sql/blind_unanswered.sql"))
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

pub async fn open(persist: &PersistHandle, key: Uuid) -> Result<Option<Opened>, PersistError> {
    crate::metrics::time_db("blind_check_open", async move {
        Ok(sqlx::query_as(include_str!("sql/blind_open.sql"))
            .bind(key)
            .fetch_optional(persist.pool())
            .await?)
    })
    .await
}

async fn standing(persist: &PersistHandle, key: Uuid) -> Result<Option<Standing>, PersistError> {
    crate::metrics::time_db("blind_check_state", async move {
        Ok(sqlx::query_as(include_str!("sql/blind_state.sql"))
            .bind(key)
            .fetch_optional(persist.pool())
            .await?)
    })
    .await
}

async fn store_ready(persist: &PersistHandle, key: Option<Uuid>) -> Result<usize, PersistError> {
    crate::metrics::time_db("blind_check_store", async move {
        let mut tx = persist.pool().begin().await?;
        let stored: Vec<i64> = sqlx::query_scalar(include_str!("sql/blind_store.sql"))
            .bind(key)
            .fetch_all(&mut *tx)
            .await?;
        if stored.is_empty() {
            return Ok(0);
        }
        sqlx::query(
            "SELECT decisions.observe(jsonb_agg(o.observation))
               FROM decisions.blind_observations o
              WHERE o.check_id = ANY($1)
             HAVING count(*) > 0",
        )
        .bind(&stored)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(stored.len())
    })
    .await
}

pub async fn state(persist: &PersistHandle, key: Uuid) -> Result<Option<Standing>, PersistError> {
    let found = standing(persist, key).await?;
    if !found.as_ref().is_some_and(|check| check.state == "ready") {
        return Ok(found);
    }
    store_ready(persist, Some(key)).await?;
    standing(persist, key).await
}

pub async fn store_all_ready(persist: &PersistHandle) -> Result<usize, PersistError> {
    store_ready(persist, None).await
}

pub async fn observe_again(persist: &PersistHandle) -> Result<(), PersistError> {
    crate::metrics::time_db("blind_check_observe_again", async move {
        sqlx::query(
            "SELECT decisions.observe(jsonb_agg(o.observation))
               FROM decisions.blind_observations o
             HAVING count(*) > 0",
        )
        .execute(persist.pool())
        .await?;
        Ok(())
    })
    .await
}

pub async fn tally(persist: &PersistHandle) -> Result<Vec<Tally>, PersistError> {
    crate::metrics::time_db("blind_check_tally", async move {
        Ok(sqlx::query_as(include_str!("sql/blind_tally.sql"))
            .fetch_all(persist.pool())
            .await?)
    })
    .await
}

pub async fn answers_were_shown(
    persist: &PersistHandle,
    records: &[i64],
) -> Result<(), PersistError> {
    crate::metrics::time_db("blind_check_answers_shown", async move {
        sqlx::query(include_str!("sql/answers_shown.sql"))
            .bind(records)
            .execute(persist.pool())
            .await?;
        Ok(())
    })
    .await
}
