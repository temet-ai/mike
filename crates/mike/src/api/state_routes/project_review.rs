use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::PgPool;
use sqlx::types::Json;

use crate::project_review::assessment::{Assessment, Counts, Decision, Finding, LessonEntry};

#[derive(Debug, Clone, Serialize)]
pub(crate) struct CountsBySession {
    pub judged: i64,
    pub used: i64,
    pub corrected: i64,
    pub ignored: i64,
    pub not_applicable: i64,
}

impl From<Counts> for CountsBySession {
    fn from(counts: Counts) -> Self {
        Self {
            judged: counts.judged,
            used: counts.used,
            corrected: counts.corrected,
            ignored: counts.ignored,
            not_applicable: counts.not_applicable,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct LessonDecision {
    pub lesson_id: i64,
    pub revision: i32,
    pub decision: Decision,
    pub decided_in_version: i32,
    pub sessions_in_14_days: CountsBySession,
    pub evidence: Vec<i64>,
    pub replaced_by: Option<i64>,
    pub note: Option<String>,
}

impl From<LessonEntry> for LessonDecision {
    fn from(entry: LessonEntry) -> Self {
        Self {
            lesson_id: entry.id,
            revision: entry.revision,
            decision: entry.decision,
            decided_in_version: entry.version,
            sessions_in_14_days: entry.counts.into(),
            evidence: entry.evidence,
            replaced_by: entry.replacement,
            note: entry.note,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct ReviewFinding {
    pub id: i64,
    pub recorded_in_version: i32,
    pub point: String,
    pub detail: String,
    pub from_project: Option<String>,
}

impl From<Finding> for ReviewFinding {
    fn from(finding: Finding) -> Self {
        Self {
            id: finding.id,
            recorded_in_version: finding.version,
            point: finding.point,
            detail: finding.detail,
            from_project: finding.project,
        }
    }
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub(crate) struct Question {
    pub id: i64,
    pub lesson_id: i64,
    pub question: String,
    pub waits_for: String,
    pub evidence: Vec<i64>,
    pub opened_at: DateTime<Utc>,
    pub from_project: Option<String>,
    pub last_asked_in_version: Option<i32>,
    pub last_asked_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct CarriedReview {
    pub checkpoint_id: i64,
    pub project: String,
    pub version: i32,
    pub reviewed_at: DateTime<Utc>,
    pub read_in_version: Option<i32>,
    pub waiting: bool,
    pub findings: Vec<ReviewFinding>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub(crate) struct ProjectReview {
    pub version: Option<i32>,
    pub reviewed_at: Option<DateTime<Utc>>,
    pub model: Option<String>,
    pub read_through: Option<DateTime<Utc>>,
    pub read_through_item: Option<i64>,
    pub verdicts_waiting: i64,
    pub oldest_waiting: Option<DateTime<Utc>>,
    pub decisions: Vec<LessonDecision>,
    pub findings: Vec<ReviewFinding>,
    pub questions: Vec<Question>,
    pub merged: Vec<CarriedReview>,
}

#[derive(Debug, sqlx::FromRow)]
struct Head {
    version: Option<i32>,
    created_at: Option<DateTime<Utc>>,
    model: Option<String>,
    body: Option<Json<Assessment>>,
    read_judged_at: Option<DateTime<Utc>>,
    read_item_id: Option<i64>,
    waiting: i64,
    oldest: Option<DateTime<Utc>>,
}

#[derive(Debug, sqlx::FromRow)]
struct CarriedRow {
    checkpoint_id: i64,
    project: String,
    version: i32,
    created_at: DateTime<Utc>,
    read_in_version: Option<i32>,
    waiting: bool,
    findings: Option<Json<Vec<Finding>>>,
}

const HEAD: &str = "WITH work AS (
    SELECT w.id, w.read_judged_at, w.read_item_id,
           least(w.read_judged_at, (SELECT min(e.judged_at) FROM state.project_review_exceptions e
                                     WHERE e.project_work_id = w.id AND e.unread)) AS since
      FROM state.project_work w WHERE w.project_id = $1 AND w.purpose = 'memory_review'
), waiting AS (
    SELECT count(*) AS verdicts, min(q.judged_at) AS oldest
      FROM state.project_verdicts_waiting q
     WHERE q.project_id = $1
       AND q.judged_at >= coalesce((SELECT since FROM work), now() - interval '24 hours')
)
SELECT c.version, c.created_at, c.model, c.body, w.read_judged_at, w.read_item_id,
       n.verdicts AS waiting, n.oldest
  FROM waiting n
  LEFT JOIN work w ON true
  LEFT JOIN LATERAL (SELECT version, created_at, model, body FROM state.actor_checkpoints
                      WHERE project_work_id = w.id ORDER BY version DESC LIMIT 1) c ON true";

const QUESTIONS: &str = "SELECT q.id, q.lesson_id, q.question, q.waits_for, q.evidence,
       q.created_at AS opened_at, coalesce(nullif(p.display_name, ''), p.project_path) AS from_project,
       s.version AS last_asked_in_version, s.created_at AS last_asked_at
  FROM state.project_review_questions q
  JOIN state.project_work w ON w.id = q.project_work_id
  LEFT JOIN state.project_work f ON f.id = q.source_work_id
  LEFT JOIN projects.projects p ON p.id = f.project_id
  LEFT JOIN state.actor_checkpoints s ON s.id = q.last_shown_by
 WHERE w.project_id = $1 AND w.purpose = 'memory_review' AND q.closed_reason IS NULL
 ORDER BY q.id";

const MERGED: &str =
    "SELECT c.id AS checkpoint_id, c.version, c.created_at, r.accepted_by IS NULL AS waiting,
       a.version AS read_in_version, c.body -> 'findings' AS findings,
       coalesce(nullif(p.display_name, ''), p.project_path) AS project
  FROM state.project_review_carries r
  JOIN state.project_work w ON w.id = r.project_work_id
  JOIN state.actor_checkpoints c ON c.id = r.checkpoint_id
  JOIN state.project_work f ON f.id = c.project_work_id
  JOIN projects.projects p ON p.id = f.project_id
  LEFT JOIN state.actor_checkpoints a ON a.id = r.accepted_by
 WHERE w.project_id = $1 AND w.purpose = 'memory_review'
 ORDER BY c.created_at, c.id";

pub(super) async fn project_review(pool: &PgPool, project: i64) -> sqlx::Result<ProjectReview> {
    let (head, questions, merged): (Head, Vec<Question>, Vec<CarriedRow>) = tokio::try_join!(
        sqlx::query_as(HEAD).bind(project).fetch_one(pool),
        sqlx::query_as(QUESTIONS).bind(project).fetch_all(pool),
        sqlx::query_as(MERGED).bind(project).fetch_all(pool),
    )?;
    let body = head.body.map(|body| body.0).unwrap_or_default();
    Ok(ProjectReview {
        version: head.version,
        reviewed_at: head.created_at,
        model: head.model,
        read_through: head.read_judged_at,
        read_through_item: head.read_item_id,
        verdicts_waiting: head.waiting,
        oldest_waiting: head.oldest,
        decisions: body.lessons.into_iter().map(Into::into).collect(),
        findings: body.findings.into_iter().map(Into::into).collect(),
        questions,
        merged: merged
            .into_iter()
            .map(|row| CarriedReview {
                checkpoint_id: row.checkpoint_id,
                project: row.project,
                version: row.version,
                reviewed_at: row.created_at,
                read_in_version: row.read_in_version,
                waiting: row.waiting,
                findings: row
                    .findings
                    .map(|findings| findings.0.into_iter().map(Into::into).collect())
                    .unwrap_or_default(),
            })
            .collect(),
    })
}
