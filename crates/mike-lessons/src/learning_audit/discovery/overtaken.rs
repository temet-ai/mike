use std::collections::BTreeMap;

use anyhow::Result;
use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use sqlx::{FromRow, PgPool};

use super::SESSIONS_PER_READ;
use super::assemble::{by_actor, lessons_overtaken_by, recovery_requests};
use super::evidence::{SessionEvidence, Span, read};
use super::recoveries::recoveries;
use crate::learning_audit::fetch::{Window, read_only};

const BEFORE_SAVING_DAYS: i64 = 3;
const AFTER_SAVING_DAYS: i64 = 7;

#[derive(Debug, Clone, FromRow)]
pub(super) struct GivenLesson {
    pub(super) lesson_id: i64,
    pub(super) session_id: Option<i64>,
    pub(super) saved_at: DateTime<Utc>,
    pub(super) project: Option<String>,
    pub(super) replacement_id: Option<i64>,
    pub(super) supplies: i64,
    pub(super) sessions: i64,
    pub(super) used: i64,
    pub(super) disputed: i64,
    pub(super) corrected_anyway: i64,
    pub(super) ignored: i64,
    pub(super) not_applicable: i64,
    pub(super) unjudged: i64,
    pub(super) supplies_after_replacement: i64,
    pub(super) last_supplied_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(in crate::learning_audit) struct LaterResult {
    pub(in crate::learning_audit) session_uuid: String,
    pub(in crate::learning_audit) check: &'static str,
    pub(in crate::learning_audit) request_ids: Vec<i64>,
    pub(in crate::learning_audit) passed_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::learning_audit) enum Sign {
    CheckPassedAfterSaving,
    FollowedAndDisputed,
    GivenAfterReplacement,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(in crate::learning_audit) struct Overtaken {
    pub(in crate::learning_audit) lesson_id: i64,
    pub(in crate::learning_audit) project: Option<String>,
    pub(in crate::learning_audit) signs: Vec<Sign>,
    pub(in crate::learning_audit) supplies: i64,
    pub(in crate::learning_audit) sessions: i64,
    pub(in crate::learning_audit) used: i64,
    pub(in crate::learning_audit) disputed: i64,
    pub(in crate::learning_audit) corrected_anyway: i64,
    pub(in crate::learning_audit) ignored: i64,
    pub(in crate::learning_audit) not_applicable: i64,
    pub(in crate::learning_audit) unjudged: i64,
    pub(in crate::learning_audit) replacement_id: Option<i64>,
    pub(in crate::learning_audit) supplies_after_replacement: i64,
    pub(in crate::learning_audit) later_result: Option<LaterResult>,
}

pub(super) fn judge(given: GivenLesson, later_result: Option<LaterResult>) -> Option<Overtaken> {
    let later_result = later_result.filter(|result| result.passed_at < given.last_supplied_at);
    let signs: Vec<Sign> = [
        (later_result.is_some(), Sign::CheckPassedAfterSaving),
        (
            given.used > 0 && given.disputed > 0,
            Sign::FollowedAndDisputed,
        ),
        (
            given.supplies_after_replacement > 0,
            Sign::GivenAfterReplacement,
        ),
    ]
    .into_iter()
    .filter(|(seen, _)| *seen)
    .map(|(_, sign)| sign)
    .collect();
    (!signs.is_empty()).then_some(Overtaken {
        lesson_id: given.lesson_id,
        project: given.project,
        signs,
        supplies: given.supplies,
        sessions: given.sessions,
        used: given.used,
        disputed: given.disputed,
        corrected_anyway: given.corrected_anyway,
        ignored: given.ignored,
        not_applicable: given.not_applicable,
        unjudged: given.unjudged,
        replacement_id: given.replacement_id,
        supplies_after_replacement: given.supplies_after_replacement,
        later_result,
    })
}

pub(super) fn results_after_lessons(session: &SessionEvidence) -> BTreeMap<i64, LaterResult> {
    let mut found = BTreeMap::new();
    let Some(session_uuid) = session.turns.first().map(|turn| turn.session_uuid.clone()) else {
        return found;
    };
    for steps in by_actor(&session.steps).values() {
        for recovery in recoveries(steps) {
            let Some(passed_at) = steps[recovery.success].answered_at else {
                continue;
            };
            for lesson in lessons_overtaken_by(&session.lessons, &recovery, steps) {
                found.entry(lesson.id).or_insert_with(|| LaterResult {
                    session_uuid: session_uuid.clone(),
                    check: recovery.family.code(),
                    request_ids: recovery_requests(&recovery, steps),
                    passed_at,
                });
            }
        }
    }
    found
}

fn source_spans(given: &[GivenLesson], end: DateTime<Utc>) -> Vec<Span> {
    let mut spans: BTreeMap<i64, Span> = BTreeMap::new();
    for lesson in given {
        let Some(session_id) = lesson.session_id else {
            continue;
        };
        let since = lesson.saved_at - TimeDelta::days(BEFORE_SAVING_DAYS);
        let until = (lesson.saved_at + TimeDelta::days(AFTER_SAVING_DAYS)).min(end);
        spans
            .entry(session_id)
            .and_modify(|span| {
                span.since = span.since.min(since);
                span.until = span.until.max(until);
            })
            .or_insert(Span {
                session_id,
                since,
                until,
                finds_since: None,
            });
    }
    spans.into_values().collect()
}

pub(in crate::learning_audit) async fn overtaken(
    pool: &PgPool,
    window: &Window,
) -> Result<Vec<Overtaken>> {
    let mut tx = read_only(pool).await?;
    let given: Vec<GivenLesson> = sqlx::query_as(include_str!("overtaken.sql"))
        .bind(window.start)
        .bind(window.end)
        .fetch_all(&mut *tx)
        .await?;
    tx.rollback().await?;
    let mut results = BTreeMap::new();
    for spans in source_spans(&given, window.end).chunks(SESSIONS_PER_READ) {
        for session in read(pool, spans).await?.values() {
            results.extend(results_after_lessons(session));
        }
    }
    Ok(given
        .into_iter()
        .filter_map(|lesson| {
            let result = results.remove(&lesson.lesson_id);
            judge(lesson, result)
        })
        .collect())
}
