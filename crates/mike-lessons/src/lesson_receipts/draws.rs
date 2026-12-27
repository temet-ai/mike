use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};

use super::after_draw::{AfterDraw, Censored, Later, after_draw};
use super::moment::Vocabulary;
use super::obligation::Checkable;
use super::questions::{OPENING, Questions};
use super::settle::Window;
use super::store::{Calls, Mentions, Span};
use super::sweep::{BATCH, BATCHES, SETTLE_MINUTES, read_texts};
use crate::store::persistence::lessons_repo::{LessonsDb, LessonsPersist as _};
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, sqlx::FromRow)]
struct DrawDue {
    draw_id: i64,
    session_id: i64,
    request_id: Option<i64>,
    agent: Option<String>,
    began_at: Option<DateTime<Utc>>,
    closed: bool,
    closed_at: Option<DateTime<Utc>>,
    turns: Vec<i64>,
    text: Option<String>,
    unfinished: i64,
    delivered: Option<bool>,
    reached_otherwise: Option<bool>,
    reached_later: Option<bool>,
    until: Option<DateTime<Utc>>,
    later_requests: Option<i32>,
}

impl DrawDue {
    fn span(&self) -> Option<Span<'_>> {
        Some(Span {
            key: self.draw_id,
            session_id: self.session_id,
            request_id: self.request_id.filter(|_| self.closed)?,
            carrier_id: None,
            carrier_turn: None,
            agent: self.agent.as_deref(),
            turns: &self.turns,
            until: self.until,
        })
    }

    fn checkable<'a>(&self, read: &'a HashMap<String, Checkable>) -> Option<&'a Checkable> {
        read.get(self.text.as_deref()?)
    }

    fn outcome(
        &self,
        read: &HashMap<String, Checkable>,
        (calls, mentions): (Calls, &Mentions),
    ) -> AfterDraw {
        let Some(checkable) = self.checkable(read) else {
            return AfterDraw::unread(Censored::TextChanged);
        };
        if self.request_id.is_none() {
            return AfterDraw::unseen(checkable, Censored::NoRequest);
        }
        if !self.closed {
            return AfterDraw::unseen(checkable, Censored::NoCapture);
        }
        let named = checkable
            .obligations
            .iter()
            .map(|obligation| obligation.action.phrase())
            .filter(|phrase| mentions.of(self.draw_id, OPENING, phrase) == Some(true));
        let window = Window {
            unfinished_requests: self.unfinished,
            calls: calls.seen,
            named_by_prompt: named.collect(),
            moment_seen: checkable
                .moment
                .as_ref()
                .and_then(|moment| mentions.of(self.draw_id, moment.kind(), &moment.seen_by())),
            ..Window::default()
        };
        let later = Later {
            requests: self.later_requests,
            calls: &calls.after,
        };
        after_draw(checkable, &window, later)
    }

    fn row(&self, outcome: AfterDraw) -> Value {
        json!({
            "draw_id": self.draw_id,
            "censored": outcome.censored.map(Censored::as_str),
            "orders": outcome.orders,
            "bans": outcome.bans,
            "names_moment": outcome.names_moment,
            "request_id": self.request_id,
            "began_at": self.began_at,
            "closed_at": self.closed_at,
            "did": outcome.did,
            "action_succeeded": outcome.action_succeeded,
            "broke": outcome.broke,
            "came_up": outcome.came_up,
            "did_before": outcome.did_before,
            "told": outcome.told,
            "delivered": self.delivered,
            "reached_otherwise": self.reached_otherwise,
            "reached_later": self.reached_later,
            "later_requests": self.later_requests,
            "did_later": outcome.did_later,
            "broke_later": outcome.broke_later,
        })
    }
}

fn questions(due: &[DrawDue], read: &HashMap<String, Checkable>) -> Questions {
    let mut asked = Questions::default();
    for draw in due.iter().filter(|draw| draw.span().is_some()) {
        if let Some(checkable) = draw.checkable(read) {
            asked.lesson(draw.draw_id, checkable, OPENING);
        }
    }
    asked.unique()
}

pub(super) async fn sweep_draws(
    persist: &PersistHandle,
    known: &Vocabulary,
    now: DateTime<Utc>,
) -> Result<u64, PersistError> {
    let mut written = 0;
    for _ in 0..BATCHES {
        let due = persist.lessons().draws_due(BATCH, now).await?;
        written += settle_draws(persist, &due, known, now).await?;
        if (due.len() as i64) < BATCH {
            break;
        }
    }
    Ok(written)
}

async fn settle_draws(
    persist: &PersistHandle,
    due: &[DrawDue],
    known: &Vocabulary,
    now: DateTime<Utc>,
) -> Result<u64, PersistError> {
    if due.is_empty() {
        return Ok(0);
    }
    let lessons = persist.lessons();
    let read = read_texts(due.iter().filter_map(|draw| draw.text.as_deref()), known);
    let asked = questions(due, &read);
    let spans: Vec<Span<'_>> = due.iter().filter_map(DrawDue::span).collect();
    let mut calls = lessons.receipt_calls(&spans, &asked.calls).await?;
    let mentions = lessons.receipt_mentions(&spans, &asked.mentions).await?;
    let rows: Vec<Value> = due
        .iter()
        .map(|draw| {
            let calls = calls.remove(&draw.draw_id).unwrap_or_default();
            draw.row(draw.outcome(&read, (calls, &mentions)))
        })
        .collect();
    lessons.write_draw_outcomes(rows, now).await
}

impl LessonsDb<'_> {
    async fn draws_due(self, limit: i64, now: DateTime<Utc>) -> Result<Vec<DrawDue>, PersistError> {
        crate::metrics::time_db("lesson_draws_due", async move {
            Ok(sqlx::query_as(include_str!("draws_due.sql"))
                .bind(limit)
                .bind(now - Duration::minutes(SETTLE_MINUTES))
                .fetch_all(self.pool())
                .await?)
        })
        .await
    }

    async fn write_draw_outcomes(
        self,
        rows: Vec<Value>,
        now: DateTime<Utc>,
    ) -> Result<u64, PersistError> {
        crate::metrics::time_db("write_lesson_draw_outcomes", async move {
            Ok(sqlx::query(include_str!("write_draws.sql"))
                .bind(Value::Array(rows))
                .bind(now)
                .execute(self.pool())
                .await?
                .rows_affected())
        })
        .await
    }
}
