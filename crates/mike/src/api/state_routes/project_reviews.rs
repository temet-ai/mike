use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use chrono::{DateTime, Duration, SubsecRound as _, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use sqlx::types::Json as Saved;

use crate::project_review::assessment::{Assessment, Decision};
use crate::project_review::text::shortened;
use crate::state::AppState;

pub(crate) const PAGE_CHARS: usize = 10_000;
const ENVELOPE_CHARS: usize = 400;
const LONGEST_WINDOW_DAYS: i64 = 7;
const SETTLE_MINUTES: i64 = 5;
const ROWS: i64 = 100;
const PROJECT_CHARS: usize = 120;

#[derive(Debug, Deserialize)]
pub(crate) struct PageQuery {
    cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Rewording {
    pub from: i64,
    pub to: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct OpenedQuestion {
    pub id: i64,
    pub lesson_id: i64,
    pub question: String,
    pub waits_for: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct NewFinding {
    pub point: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReviewEntry {
    pub project: String,
    pub project_id: i64,
    pub version: i32,
    pub checkpoint_id: i64,
    pub accepted_at: DateTime<Utc>,
    pub kept: Vec<i64>,
    pub watched: Vec<i64>,
    pub reworded: Vec<Rewording>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prompt_only: Vec<i64>,
    pub questions: Vec<OpenedQuestion>,
    pub findings: Vec<NewFinding>,
    pub findings_standing: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReviewPage {
    pub since: DateTime<Utc>,
    pub until: DateTime<Utc>,
    pub entries: Vec<ReviewEntry>,
    pub next: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cursor {
    since: DateTime<Utc>,
    until: DateTime<Utc>,
    after: DateTime<Utc>,
    after_id: i64,
}

impl Cursor {
    fn encode(self) -> String {
        format!(
            "{}.{}.{}.{}",
            self.since.timestamp_micros(),
            self.until.timestamp_micros(),
            self.after.timestamp_micros(),
            self.after_id
        )
    }

    fn decode(text: &str) -> Option<Self> {
        let parts: Vec<i64> = text
            .split('.')
            .map(|part| part.parse().ok())
            .collect::<Option<_>>()?;
        let [since, until, after, after_id] = parts[..] else {
            return None;
        };
        Some(Self {
            since: DateTime::from_timestamp_micros(since)?,
            until: DateTime::from_timestamp_micros(until)?,
            after: DateTime::from_timestamp_micros(after)?,
            after_id,
        })
    }
}

#[derive(Debug, sqlx::FromRow)]
struct Row {
    id: i64,
    version: i32,
    created_at: DateTime<Utc>,
    body: Saved<Assessment>,
    project_id: i64,
    project: String,
    questions: Saved<Vec<OpenedQuestion>>,
}

impl Row {
    fn entry(self) -> ReviewEntry {
        let body = self.body.0;
        let decided = |decision| {
            body.lessons
                .iter()
                .filter(move |entry| entry.version == self.version && entry.decision == decision)
        };
        let new: Vec<NewFinding> = body
            .findings
            .iter()
            .filter(|finding| finding.first_recorded_in(self.version))
            .map(|finding| NewFinding {
                point: finding.point.clone(),
                detail: finding.detail.clone(),
            })
            .collect();
        ReviewEntry {
            project: shortened(&self.project, PROJECT_CHARS),
            project_id: self.project_id,
            version: self.version,
            checkpoint_id: self.id,
            accepted_at: self.created_at,
            kept: decided(Decision::Keep)
                .filter(|entry| !entry.prompt_only)
                .map(|entry| entry.id)
                .collect(),
            prompt_only: decided(Decision::Keep)
                .filter(|entry| entry.prompt_only)
                .map(|entry| entry.id)
                .collect(),
            watched: decided(Decision::Watch).map(|entry| entry.id).collect(),
            reworded: decided(Decision::Reword)
                .filter_map(|entry| entry.replacement.map(|to| Rewording { from: entry.id, to }))
                .collect(),
            questions: self.questions.0,
            findings_standing: body.findings.len() - new.len(),
            findings: new,
        }
    }
}

const PAGE: &str = "SELECT c.id, c.version, c.created_at, c.body, p.id AS project_id,
       coalesce(nullif(p.display_name, ''), p.project_path) AS project,
       coalesce(q.opened, '[]') AS questions
  FROM state.actor_checkpoints c
  JOIN state.project_work w ON w.id = c.project_work_id AND w.purpose = 'memory_review'
  JOIN projects.projects p ON p.id = w.project_id
  LEFT JOIN LATERAL (
       SELECT jsonb_agg(jsonb_build_object('id', o.id, 'lesson_id', o.lesson_id,
                        'question', o.question, 'waits_for', o.waits_for) ORDER BY o.id) AS opened
         FROM state.project_review_questions o WHERE o.opened_by = c.id) q ON true
 WHERE c.created_at >= $1 AND c.created_at < $2 AND (c.created_at, c.id) > ($3, $4)
 ORDER BY c.created_at, c.id
 LIMIT $5";

const NOTES: &str = "SELECT n.data ->> 'project_reviews_until' AS until, n.created_at
  FROM workspace.session_notes n
 WHERE n.kind = 'reading' AND n.tags @> ARRAY['memory-review']
   AND n.created_at > now() - make_interval(days => $1::int)
   AND n.data ->> 'project_reviews_until' IS NOT NULL";

async fn window(pool: &PgPool) -> sqlx::Result<Cursor> {
    let now: DateTime<Utc> = sqlx::query_scalar("SELECT clock_timestamp()")
        .fetch_one(pool)
        .await?;
    let until = (now - Duration::minutes(SETTLE_MINUTES)).trunc_subsecs(0);
    let notes: Vec<(String, DateTime<Utc>)> = sqlx::query_as(NOTES)
        .bind(i32::try_from(LONGEST_WINDOW_DAYS).unwrap_or(i32::MAX))
        .fetch_all(pool)
        .await?;
    let earliest = until - Duration::days(LONGEST_WINDOW_DAYS);
    let since = notes
        .iter()
        .filter_map(|(text, written)| {
            let value = DateTime::parse_from_rfc3339(text).ok()?.with_timezone(&Utc);
            (value <= *written).then_some(value)
        })
        .max()
        .map_or(earliest, |value| value.max(earliest));
    Ok(Cursor {
        since,
        until,
        after: since,
        after_id: 0,
    })
}

fn page(cursor: Cursor, entries: Vec<ReviewEntry>, more_rows: bool) -> ReviewPage {
    let mut size = ENVELOPE_CHARS;
    let mut shown: Vec<ReviewEntry> = Vec::new();
    let mut more = more_rows;
    for entry in entries {
        let chars = serde_json::to_string(&entry).map_or(PAGE_CHARS, |json| json.chars().count());
        if !shown.is_empty() && size + chars + 1 > PAGE_CHARS {
            more = true;
            break;
        }
        size += chars + 1;
        shown.push(entry);
    }
    let next = shown.last().filter(|_| more).map(|last| {
        Cursor {
            after: last.accepted_at,
            after_id: last.checkpoint_id,
            ..cursor
        }
        .encode()
    });
    ReviewPage {
        since: cursor.since,
        until: cursor.until,
        entries: shown,
        next,
    }
}

async fn read(pool: &PgPool, cursor: Cursor) -> sqlx::Result<ReviewPage> {
    let rows: Vec<Row> = sqlx::query_as(PAGE)
        .bind(cursor.since)
        .bind(cursor.until)
        .bind(cursor.after)
        .bind(cursor.after_id)
        .bind(ROWS)
        .fetch_all(pool)
        .await?;
    let more_rows = i64::try_from(rows.len()).is_ok_and(|count| count == ROWS);
    let entries = rows.into_iter().map(Row::entry).collect();
    Ok(page(cursor, entries, more_rows))
}

pub(crate) async fn get_project_reviews(
    State(state): State<AppState>,
    Query(query): Query<PageQuery>,
) -> Result<Json<ReviewPage>, StatusCode> {
    let persist = state.persist().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let failed = |error: sqlx::Error| {
        tracing::warn!(%error, "get_project_reviews: the reviews could not be read");
        StatusCode::INTERNAL_SERVER_ERROR
    };
    let cursor = match query.cursor.as_deref() {
        Some(text) => Cursor::decode(text).ok_or(StatusCode::BAD_REQUEST)?,
        None => window(persist.pool()).await.map_err(failed)?,
    };
    read(persist.pool(), cursor).await.map(Json).map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cursor_reads_back_and_a_malformed_one_is_refused() {
        let cursor = Cursor {
            since: DateTime::UNIX_EPOCH,
            until: DateTime::UNIX_EPOCH + Duration::microseconds(5),
            after: DateTime::UNIX_EPOCH + Duration::microseconds(3),
            after_id: 9,
        };
        assert_eq!(Cursor::decode(&cursor.encode()), Some(cursor));
        for text in ["", "1.2.3", "1.2.3.x", "1.2.3.4.5"] {
            assert_eq!(Cursor::decode(text), None, "{text}");
        }
    }
}
