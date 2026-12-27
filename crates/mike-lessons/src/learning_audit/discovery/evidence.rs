use std::collections::BTreeMap;

use anyhow::Result;
use chrono::{DateTime, TimeDelta, Utc};
use sqlx::{FromRow, PgPool};

use super::steps::Step;
use crate::learning_audit::fetch::{Window, read_only};

const LOOKBACK_DAYS: i64 = 3;

#[derive(Debug, Clone, FromRow)]
pub(super) struct Turn {
    pub(super) id: i64,
    pub(super) session_id: i64,
    pub(super) start_request_id: i64,
    pub(super) end_request_id: i64,
    pub(super) closed_at: Option<DateTime<Utc>>,
    pub(super) reaction: Option<String>,
    pub(super) delivery: Option<String>,
    pub(super) evidence_quality: Option<String>,
    pub(super) judged_at: Option<DateTime<Utc>>,
    pub(super) change_request_id: Option<i64>,
    pub(super) changer: Option<i64>,
    pub(super) observation_request_id: Option<i64>,
    pub(super) observation_use_id: Option<i64>,
    pub(super) observation_at: Option<DateTime<Utc>>,
    pub(super) observer: Option<i64>,
    pub(super) session_uuid: String,
    pub(super) project_id: i64,
    pub(super) project_path: String,
}

impl Turn {
    pub(super) fn known_success_at(
        &self,
        answered_at: Option<DateTime<Utc>>,
    ) -> Option<DateTime<Utc>> {
        self.verified_success()
            .then_some(answered_at?.max(self.judged_at?))
    }

    fn success_judged_since(&self, since: DateTime<Utc>) -> bool {
        self.verified_success() && self.judged_at.is_some_and(|at| at >= since)
    }

    fn verified_success(&self) -> bool {
        let reaction = self.reaction.as_deref();
        let delivered = matches!(self.delivery.as_deref(), Some("shipped" | "delivered"));
        self.evidence_quality.as_deref() == Some("verified")
            && !matches!(reaction, Some("corrected" | "redirected"))
            && (reaction == Some("accepted") || delivered)
    }
}

#[derive(Debug, Clone, FromRow)]
pub(super) struct SavedLesson {
    pub(super) id: i64,
    pub(super) session_id: i64,
    pub(super) text: String,
    pub(super) saved_request_id: Option<i64>,
}

#[derive(Debug, Default)]
pub(super) struct SessionEvidence {
    pub(super) steps: Vec<Step>,
    pub(super) turns: Vec<Turn>,
    pub(super) lessons: Vec<SavedLesson>,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Span {
    pub(super) session_id: i64,
    pub(super) since: DateTime<Utc>,
    pub(super) until: DateTime<Utc>,
    pub(super) finds_since: Option<DateTime<Utc>>,
}

impl Span {
    pub(super) fn answered_since(&self, turns: &[Turn]) -> Option<DateTime<Utc>> {
        self.finds_since
            .filter(|since| !turns.iter().any(|turn| turn.success_judged_since(*since)))
    }
}

#[derive(Debug, Clone, Copy, FromRow)]
pub(super) struct LaterSupply {
    pub(super) lesson_id: i64,
    pub(super) after_request_id: i64,
    pub(super) supplies: i64,
    pub(super) sessions: i64,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct SupplyQuestion {
    pub(super) lesson_id: i64,
    pub(super) session_id: i64,
    pub(super) after_request_id: i64,
}

pub(super) async fn active_spans(pool: &PgPool, window: &Window) -> Result<Vec<Span>> {
    let mut tx = read_only(pool).await?;
    let sessions: Vec<i64> = sqlx::query_scalar(include_str!("sessions.sql"))
        .bind(window.start)
        .bind(window.end)
        .fetch_all(&mut *tx)
        .await?;
    tx.rollback().await?;
    Ok(sessions
        .into_iter()
        .map(|session_id| Span {
            session_id,
            since: window.start - TimeDelta::days(LOOKBACK_DAYS),
            until: window.end,
            finds_since: Some(window.start),
        })
        .collect())
}

pub(super) async fn read(pool: &PgPool, spans: &[Span]) -> Result<BTreeMap<i64, SessionEvidence>> {
    let sessions: Vec<i64> = spans.iter().map(|span| span.session_id).collect();
    let since: Vec<DateTime<Utc>> = spans.iter().map(|span| span.since).collect();
    let until: Vec<DateTime<Utc>> = spans.iter().map(|span| span.until).collect();
    let mut tx = read_only(pool).await?;
    let turns: Vec<Turn> = sqlx::query_as(include_str!("turns.sql"))
        .bind(&sessions)
        .bind(&until)
        .fetch_all(&mut *tx)
        .await?;
    let mut out: BTreeMap<i64, SessionEvidence> = BTreeMap::new();
    for turn in turns {
        out.entry(turn.session_id).or_default().turns.push(turn);
    }
    let answered_since: Vec<Option<DateTime<Utc>>> = spans
        .iter()
        .map(|span| {
            let turns = out
                .get(&span.session_id)
                .map(|found| found.turns.as_slice());
            span.answered_since(turns.unwrap_or_default())
        })
        .collect();
    let steps: Vec<Step> = sqlx::query_as(include_str!("steps.sql"))
        .bind(&sessions)
        .bind(&since)
        .bind(&until)
        .bind(&answered_since)
        .fetch_all(&mut *tx)
        .await?;
    let lessons: Vec<SavedLesson> = sqlx::query_as(include_str!("lessons.sql"))
        .bind(&sessions)
        .bind(&until)
        .fetch_all(&mut *tx)
        .await?;
    tx.rollback().await?;
    for step in steps {
        out.entry(step.session_id).or_default().steps.push(step);
    }
    for lesson in lessons {
        out.entry(lesson.session_id)
            .or_default()
            .lessons
            .push(lesson);
    }
    Ok(out)
}

pub(super) async fn later_supplies(
    pool: &PgPool,
    asked: &[SupplyQuestion],
    until: DateTime<Utc>,
) -> Result<Vec<LaterSupply>> {
    if asked.is_empty() {
        return Ok(Vec::new());
    }
    let lessons: Vec<i64> = asked.iter().map(|one| one.lesson_id).collect();
    let sessions: Vec<i64> = asked.iter().map(|one| one.session_id).collect();
    let after: Vec<i64> = asked.iter().map(|one| one.after_request_id).collect();
    let mut tx = read_only(pool).await?;
    let found = sqlx::query_as(include_str!("later_supplies.sql"))
        .bind(&lessons)
        .bind(&sessions)
        .bind(&after)
        .bind(until)
        .fetch_all(&mut *tx)
        .await?;
    tx.rollback().await?;
    Ok(found)
}
