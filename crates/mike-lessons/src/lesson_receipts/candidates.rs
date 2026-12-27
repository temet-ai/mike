use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};

use super::moment::Vocabulary;
use super::obligation::Checkable;
use super::questions::{NAMES, PHRASE, Questions};
use super::settle::{self, LESSON_ACTION, LESSON_MOMENT, Receipt, Unsettled, Window};
use super::store::{Mentions, Span};
use super::sweep::{BATCH, BATCHES, SETTLE_MINUTES, read_texts};
use crate::store::persistence::lessons_repo::{LessonsDb, LessonsPersist as _};
use crate::store::persistence::{PersistError, PersistHandle};

const CURRENT: [&str; 2] = [LESSON_ACTION, LESSON_MOMENT];
const TEXT_CHANGED: &str = "text_changed";

#[derive(Debug, Clone, sqlx::FromRow)]
pub(super) struct KeptBackDue {
    pub item_id: i64,
    pub lesson_id: i64,
    pub lesson_revision: i32,
    pub session_id: i64,
    pub request_id: i64,
    pub agent: Option<String>,
    pub turn_id: i64,
    pub turns: Vec<i64>,
    pub began_at: DateTime<Utc>,
    pub closed: bool,
    pub closed_at: DateTime<Utc>,
    pub text: Option<String>,
    pub unfinished: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Seen {
    pub applicable: Option<bool>,
    pub both_ways: Option<bool>,
    pub unsettled: Option<&'static str>,
    pub source: &'static str,
    pub source_key: String,
    pub evidence: Value,
}

impl Seen {
    fn nothing(why: &'static str, turn_id: i64) -> Self {
        Self {
            applicable: None,
            both_ways: None,
            unsettled: Some(why),
            source: LESSON_ACTION,
            source_key: format!("turn:{turn_id}"),
            evidence: json!({}),
        }
    }

    fn of(receipt: Receipt) -> Self {
        let why = receipt
            .result
            .err()
            .unwrap_or(Unsettled::OpportunityUnclear);
        Self {
            applicable: receipt.applicable,
            both_ways: receipt.both_ways,
            unsettled: receipt.applicable.is_none().then(|| why.as_str()),
            source: receipt.source,
            source_key: receipt.source_key,
            evidence: receipt.evidence,
        }
    }
}

impl KeptBackDue {
    fn can_be_read(&self) -> bool {
        self.closed && self.text.is_some()
    }

    fn span(&self) -> Span<'_> {
        Span {
            key: self.item_id,
            session_id: self.session_id,
            request_id: self.request_id,
            carrier_id: None,
            carrier_turn: None,
            agent: self.agent.as_deref(),
            turns: &self.turns,
            until: None,
        }
    }

    fn checkable<'a>(&self, read: &'a HashMap<String, Checkable>) -> Option<&'a Checkable> {
        read.get(self.text.as_deref()?)
    }

    pub(super) fn seen(&self, checkable: Option<&Checkable>, window: &Window) -> Seen {
        let Some(checkable) = checkable else {
            return Seen::nothing(TEXT_CHANGED, self.turn_id);
        };
        if !self.closed {
            return Seen::nothing(Unsettled::NoCapture.as_str(), self.turn_id);
        }
        Seen::of(settle::lesson(checkable, window))
    }

    fn window(&self, checkable: Option<&Checkable>, mentions: &Mentions) -> Window {
        let moment = checkable.and_then(|checkable| checkable.moment.as_ref());
        Window {
            turn_id: self.turn_id,
            exposed_at: Some(self.began_at),
            unfinished_requests: self.unfinished,
            moment_seen: moment
                .and_then(|moment| mentions.of(self.item_id, moment.kind(), &moment.seen_by())),
            names_seen: checkable
                .and_then(Checkable::names_pattern)
                .and_then(|names| mentions.of(self.item_id, NAMES, &names)),
            ..Window::default()
        }
    }

    fn row(&self, seen: &Seen) -> Value {
        json!({
            "item_id": self.item_id,
            "lesson_id": self.lesson_id,
            "lesson_revision": self.lesson_revision,
            "session_id": self.session_id,
            "request_id": self.request_id,
            "applicable": seen.applicable,
            "both_ways": seen.both_ways,
            "unsettled": seen.unsettled,
            "source": seen.source,
            "source_key": seen.source_key,
            "evidence": seen.evidence,
            "closed_at": self.closed_at,
        })
    }
}

fn questions(due: &[KeptBackDue], read: &HashMap<String, Checkable>) -> Questions {
    let mut asked = Questions::default();
    for one in due.iter().filter(|one| one.can_be_read()) {
        if let Some(checkable) = one.checkable(read) {
            asked.lesson(one.item_id, checkable, PHRASE);
        }
    }
    asked.unique()
}

pub(super) async fn sweep_kept_back(
    persist: &PersistHandle,
    known: &Vocabulary,
    now: DateTime<Utc>,
) -> Result<u64, PersistError> {
    let mut written = 0;
    for _ in 0..BATCHES {
        let due = persist.lessons().kept_back_due(BATCH, now).await?;
        written += settle_kept_back(persist, &due, known, now).await?;
        if (due.len() as i64) < BATCH {
            break;
        }
    }
    Ok(written)
}

async fn settle_kept_back(
    persist: &PersistHandle,
    due: &[KeptBackDue],
    known: &Vocabulary,
    now: DateTime<Utc>,
) -> Result<u64, PersistError> {
    if due.is_empty() {
        return Ok(0);
    }
    let lessons = persist.lessons();
    let read = read_texts(due.iter().filter_map(|one| one.text.as_deref()), known);
    let asked = questions(due, &read);
    let spans: Vec<Span<'_>> = due
        .iter()
        .filter(|one| one.can_be_read())
        .map(KeptBackDue::span)
        .collect();
    let mut calls = lessons.receipt_calls(&spans, &asked.calls).await?;
    let mentions = lessons.receipt_mentions(&spans, &asked.mentions).await?;
    let rows: Vec<Value> = due
        .iter()
        .map(|one| {
            let checkable = one.checkable(&read);
            let mut window = one.window(checkable, &mentions);
            let found = calls.remove(&one.item_id).unwrap_or_default();
            (window.calls, window.proven) = (found.seen, found.proven);
            one.row(&one.seen(checkable, &window))
        })
        .collect();
    lessons.write_kept_back(rows, now).await
}

impl LessonsDb<'_> {
    async fn kept_back_due(
        self,
        limit: i64,
        now: DateTime<Utc>,
    ) -> Result<Vec<KeptBackDue>, PersistError> {
        crate::metrics::time_db("lesson_candidates_due", async move {
            Ok(sqlx::query_as(include_str!("candidates_due.sql"))
                .bind(limit)
                .bind(now - Duration::minutes(SETTLE_MINUTES))
                .bind(&CURRENT[..])
                .fetch_all(self.pool())
                .await?)
        })
        .await
    }

    async fn write_kept_back(
        self,
        rows: Vec<Value>,
        now: DateTime<Utc>,
    ) -> Result<u64, PersistError> {
        crate::metrics::time_db("write_lesson_candidates", async move {
            Ok(sqlx::query(include_str!("write_candidates.sql"))
                .bind(Value::Array(rows))
                .bind(now)
                .execute(self.pool())
                .await?
                .rows_affected())
        })
        .await
    }
}

#[cfg(test)]
#[path = "candidates_tests.rs"]
pub(crate) mod tests;
