use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::Serialize;

use super::PersistError;

pub const LATER: &str = "the_later_exchange";
pub const EARLIER: &str = "the_earlier_exchange";
pub const NEITHER: &str = "neither";
pub const TYPED_AHEAD: &str = "typed_ahead";

const SHORTEST_QUOTE: i32 = 40;
const MAY_OVERLAP_WITHIN: f32 = 2.0;

#[derive(Debug, Clone, Copy)]
pub struct Said<'a> {
    pub session_id: i64,
    pub message_id: i64,
    pub text: &'a str,
}

#[derive(Debug, sqlx::FromRow)]
struct Unread {
    session_id: i64,
    message_id: i64,
    text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct Link {
    pub message_id: i64,
    pub session_id: i64,
    pub later_turn_id: Option<i64>,
    pub earlier_turn_id: Option<i64>,
    pub read_as: Option<String>,
    pub is_quoted: bool,
    pub open_because: Option<String>,
    pub seconds_after: Option<f32>,
}

impl Link {
    pub fn turn_id(&self) -> Option<i64> {
        match self.read_as.as_deref()? {
            EARLIER => self.earlier_turn_id,
            _ => self.later_turn_id,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open_because.is_some()
    }

    pub fn may_overlap(&self) -> bool {
        self.open_because.as_deref() == Some(TYPED_AHEAD)
    }
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct ToAsk {
    #[sqlx(flatten)]
    pub link: Link,
    pub fitted_as: Option<String>,
    pub is_asked: bool,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    pub message_id: i64,
    pub fitted_as: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answers {
    Turn(i64),
    Neither,
    NobodyKnows,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InForce {
    pub answers: Answers,
    pub is_open: bool,
    pub changed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, sqlx::FromRow)]
struct InForceRow {
    message_id: i64,
    turn_id: Option<i64>,
    says: Option<String>,
    is_open: bool,
    changed_at: Option<DateTime<Utc>>,
}

impl InForceRow {
    fn link(&self) -> InForce {
        InForce {
            answers: match (self.turn_id, &self.says) {
                (Some(turn), _) => Answers::Turn(turn),
                (None, Some(_)) => Answers::Neither,
                (None, None) => Answers::NobodyKnows,
            },
            is_open: self.is_open,
            changed_at: self.changed_at,
        }
    }
}

pub type Links = HashMap<i64, InForce>;

impl crate::store::persistence::dossier_repo::DossierDb<'_> {
    pub async fn read_links(
        self,
        messages: &[Said<'_>],
    ) -> Result<HashMap<i64, Link>, PersistError> {
        if messages.is_empty() {
            return Ok(HashMap::new());
        }
        let sessions: Vec<i64> = messages.iter().map(|said| said.session_id).collect();
        let ids: Vec<i64> = messages.iter().map(|said| said.message_id).collect();
        let texts: Vec<&str> = messages.iter().map(|said| said.text).collect();
        crate::metrics::time_db("reply_links_read", async move {
            let rows: Vec<Link> = sqlx::query_as(include_str!("read.sql"))
                .bind(&sessions)
                .bind(&ids)
                .bind(&texts)
                .bind(SHORTEST_QUOTE)
                .bind(MAY_OVERLAP_WITHIN)
                .fetch_all(&self.pool)
                .await?;
            Ok(rows.into_iter().map(|row| (row.message_id, row)).collect())
        })
        .await
    }

    pub async fn link_new_messages(
        self,
        sessions: Option<&[i64]>,
        (since, most): (DateTime<Utc>, i64),
        at: DateTime<Utc>,
    ) -> Result<u64, PersistError> {
        let unread: Vec<Unread> = crate::metrics::time_db("reply_links_unread", async {
            sqlx::query_as(include_str!("unread.sql"))
                .bind(sessions)
                .bind(since)
                .bind(most)
                .fetch_all(&self.pool)
                .await
        })
        .await?;
        let messages: Vec<Said<'_>> = unread
            .iter()
            .map(|new| Said {
                session_id: new.session_id,
                message_id: new.message_id,
                text: &new.text,
            })
            .collect();
        let read = self.read_links(&messages).await?;
        if read.is_empty() {
            return Ok(0);
        }
        let rows = serde_json::to_value(read.into_values().collect::<Vec<_>>())?;
        crate::metrics::time_db("reply_links_record", async move {
            Ok(sqlx::query(include_str!("record.sql"))
                .bind(&rows)
                .bind(at)
                .execute(&self.pool)
                .await?
                .rows_affected())
        })
        .await
    }

    pub async fn links_in_force(self, sessions: &[i64]) -> Result<Links, PersistError> {
        crate::metrics::time_db("reply_links_in_force", async move {
            let rows: Vec<InForceRow> = sqlx::query_as(include_str!("in_force.sql"))
                .bind(sessions)
                .fetch_all(&self.pool)
                .await?;
            Ok(rows
                .iter()
                .map(|row| (row.message_id, row.link()))
                .collect())
        })
        .await
    }

    pub async fn links_to_ask(
        self,
        since: DateTime<Utc>,
        most: i64,
    ) -> Result<Vec<ToAsk>, PersistError> {
        crate::metrics::time_db("reply_links_to_ask", async move {
            Ok(sqlx::query_as(include_str!("to_ask.sql"))
                .bind(since)
                .bind(most)
                .fetch_all(&self.pool)
                .await?)
        })
        .await
    }

    pub async fn links_were_asked(
        self,
        asked: &[Asked],
        at: DateTime<Utc>,
    ) -> Result<(), PersistError> {
        if asked.is_empty() {
            return Ok(());
        }
        let (ids, answers): (Vec<i64>, Vec<Option<&str>>) = asked
            .iter()
            .map(|one| (one.message_id, one.fitted_as.as_deref()))
            .unzip();
        crate::metrics::time_db("reply_links_asked", async move {
            sqlx::query(include_str!("asked.sql"))
                .bind(&ids)
                .bind(&answers)
                .bind(at)
                .execute(&self.pool)
                .await?;
            Ok(())
        })
        .await
    }

    pub async fn links_follow_the_operator(self, at: DateTime<Utc>) -> Result<u64, PersistError> {
        crate::metrics::time_db("reply_links_follow_the_operator", async move {
            let followed = sqlx::query(include_str!("follow_the_operator.sql"))
                .bind(at)
                .execute(&self.pool)
                .await?
                .rows_affected();
            sqlx::query(include_str!("ledger_follows.sql"))
                .execute(&self.pool)
                .await?;
            Ok(followed)
        })
        .await
    }

    pub async fn sessions_linked_after_their_facts(
        self,
        since: DateTime<Utc>,
        most: i64,
    ) -> Result<Vec<i64>, PersistError> {
        crate::metrics::time_db("reply_links_facts_are_older", async move {
            Ok(sqlx::query_scalar(include_str!("facts_are_older.sql"))
                .bind(since)
                .bind(most)
                .fetch_all(&self.pool)
                .await?)
        })
        .await
    }
}

#[cfg(test)]
mod tests;
