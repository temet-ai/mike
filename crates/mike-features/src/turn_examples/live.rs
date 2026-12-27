use chrono::{DateTime, Utc};

use super::Turn;
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct LiveAnswer {
    pub point: String,
    pub variant: String,
    pub axis: String,
    pub item_key: String,
    pub answer: String,
    pub asked_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asked<'a> {
    pub point: &'a str,
    pub variant: &'a str,
    pub axis: &'a str,
    pub item_key: &'a str,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LiveAnswers(pub Vec<LiveAnswer>);

impl LiveAnswers {
    pub fn to(&self, asked: Asked<'_>) -> Option<&LiveAnswer> {
        self.0.iter().find(|live| {
            asked
                == Asked {
                    point: &live.point,
                    variant: &live.variant,
                    axis: &live.axis,
                    item_key: &live.item_key,
                }
        })
    }

    pub async fn about(persist: &PersistHandle, turns: &[Turn]) -> Result<Self, PersistError> {
        let ids: Vec<i64> = turns.iter().map(|turn| turn.context.turn_id).collect();
        let sessions = turns.iter().map(|turn| turn.context.session_id);
        Self::given(persist, sessions.collect(), (&ids, &[])).await
    }

    pub async fn to_messages(
        persist: &PersistHandle,
        sessions: Vec<i64>,
        messages: &[i64],
    ) -> Result<Self, PersistError> {
        Self::given(persist, sessions, (&[], messages)).await
    }

    async fn given(
        persist: &PersistHandle,
        mut sessions: Vec<i64>,
        (turns, messages): (&[i64], &[i64]),
    ) -> Result<Self, PersistError> {
        sessions.sort_unstable();
        sessions.dedup();
        crate::metrics::time_db("turn_live_answers", async move {
            let answers = sqlx::query_as(include_str!("live_answers.sql"))
                .bind(&sessions)
                .bind(turns)
                .bind(messages)
                .fetch_all(persist.pool())
                .await?;
            Ok(Self(answers))
        })
        .await
    }
}
