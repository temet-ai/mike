use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::types::Json;
use sqlx::{FromRow, PgConnection};

use super::PersistError;
use super::lessons_repo::LessonsDb;
use super::project_work::Claim;
use crate::lesson_promotion::STANDING_FILE;
use crate::project_review::assessment::{Assessment, Counts, Finding, Key, LessonEntry};
use crate::project_review::carries::Carried;
use crate::project_review::evidence::{InstructionFile, Verdict};
use crate::project_review::lesson::{Author, Lesson, Replaced};
use crate::project_review::questions::OpenQuestion;
use crate::scoped_work::Executor;

mod merge;
mod writes;

pub use merge::carry_review;
pub use writes::{
    NewVersion, close_questions, close_unused_questions, drop_exceptions, follow_rewordings,
    give_only_for_prompts, insert_version, lock_lessons, mark_carries_read, mark_questions_shown,
    open_questions, retire_disputed, settle,
};

pub const MIN_WAITING: i64 = 20;
const READ_LIMIT: i64 = 320;

#[derive(Debug, Clone, FromRow)]
pub struct ReviewClaim {
    #[sqlx(flatten)]
    pub work: Claim,
    read_judged_at: DateTime<Utc>,
    read_item_id: i64,
}

impl ReviewClaim {
    pub fn position(&self) -> Key {
        Key {
            judged_at: self.read_judged_at,
            item_id: self.read_item_id,
        }
    }
}

#[derive(Debug, FromRow)]
struct VersionRow {
    version: i32,
    body: Value,
}

#[derive(Debug, FromRow)]
struct LessonRow {
    id: i64,
    revision: i32,
    text: String,
    author: String,
    worked_example: bool,
    active: bool,
    own: bool,
    judged: i64,
    used: i64,
    corrected: i64,
    disputed: i64,
    ignored: i64,
    not_applicable: i64,
    rewordings: i64,
    replaces: Option<i64>,
    replaced_text: Option<String>,
    in_rules_file: bool,
    reach: String,
}

impl LessonRow {
    fn with_entries(self, entries: &[LessonEntry]) -> Lesson {
        let entry = |id: i64| entries.iter().find(|entry| entry.id == id);
        Lesson {
            counts: Counts {
                judged: self.judged,
                used: self.used,
                corrected: self.corrected,
                ignored: self.ignored,
                not_applicable: self.not_applicable,
            },
            replaces: self.replaces.map(|id| Replaced {
                id,
                text: self.replaced_text.unwrap_or_default(),
                counts: entry(id).map(|entry| entry.counts),
            }),
            last: entry(self.id).cloned(),
            id: self.id,
            revision: self.revision,
            text: self.text,
            author: Author::from_code(&self.author),
            worked_example: self.worked_example,
            active: self.active,
            own: self.own,
            disputed: self.disputed,
            rewordings: self.rewordings,
            in_rules_file: self.in_rules_file,
            reach: self.reach,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct CopyOfLesson {
    pub lesson_id: i64,
    pub place: String,
}

#[derive(Debug, FromRow)]
struct CarriedRow {
    checkpoint_id: i64,
    version: i32,
    findings: Option<Json<Vec<Finding>>>,
    project: String,
}

pub async fn copies(
    conn: &mut PgConnection,
    ids: &[i64],
) -> Result<Vec<CopyOfLesson>, PersistError> {
    Ok(sqlx::query_as(include_str!("copies.sql"))
        .bind(ids)
        .bind(STANDING_FILE)
        .fetch_all(conn)
        .await?)
}

pub async fn last_version(
    conn: &mut PgConnection,
    work: i64,
) -> Result<Option<Assessment>, PersistError> {
    let row: Option<VersionRow> = sqlx::query_as(
        "SELECT version, body FROM state.actor_checkpoints
          WHERE project_work_id = $1 ORDER BY version DESC LIMIT 1",
    )
    .bind(work)
    .fetch_optional(conn)
    .await?;
    row.map(|row| {
        let mut body: Assessment = serde_json::from_value(row.body).map_err(|error| {
            PersistError::DataInvariant(format!("a saved project review is not readable: {error}"))
        })?;
        body.version = row.version;
        Ok(body)
    })
    .transpose()
}

pub async fn project_name(conn: &mut PgConnection, project: i64) -> Result<String, PersistError> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(nullif(display_name, ''), project_path) FROM projects.projects WHERE id = $1",
    )
    .bind(project)
    .fetch_one(conn)
    .await?)
}

pub async fn waiting_verdicts(
    conn: &mut PgConnection,
    claim: &Claim,
) -> Result<Vec<Verdict>, PersistError> {
    Ok(sqlx::query_as(include_str!("verdicts.sql"))
        .bind(claim.project_id)
        .bind(claim.id)
        .bind(READ_LIMIT)
        .fetch_all(conn)
        .await?)
}

pub async fn lessons(
    conn: &mut PgConnection,
    claim: &Claim,
    ids: &[i64],
) -> Result<Vec<Lesson>, PersistError> {
    let rows: Vec<LessonRow> = sqlx::query_as(include_str!("lessons.sql"))
        .bind(claim.project_id)
        .bind(ids)
        .fetch_all(&mut *conn)
        .await?;
    let named: Vec<i64> = rows
        .iter()
        .flat_map(|row| std::iter::once(row.id).chain(row.replaces))
        .collect();
    let entries: Vec<Json<LessonEntry>> = sqlx::query_scalar(include_str!("last_entries.sql"))
        .bind(claim.id)
        .bind(&named)
        .fetch_all(conn)
        .await?;
    let entries: Vec<LessonEntry> = entries.into_iter().map(|entry| entry.0).collect();
    Ok(rows
        .into_iter()
        .map(|row| row.with_entries(&entries))
        .collect())
}

pub async fn repeats_of(
    conn: &mut PgConnection,
    ids: &[i64],
) -> Result<Vec<(i64, i64)>, PersistError> {
    super::lessons::repeats::pairs(conn, Some(ids)).await
}

pub async fn asked(conn: &mut PgConnection, work: i64) -> Result<Vec<OpenQuestion>, PersistError> {
    Ok(sqlx::query_as(include_str!("open_questions.sql"))
        .bind(work)
        .fetch_all(conn)
        .await?)
}

pub async fn carried(conn: &mut PgConnection, work: i64) -> Result<Vec<Carried>, PersistError> {
    let rows: Vec<CarriedRow> = sqlx::query_as(include_str!("carried.sql"))
        .bind(work)
        .fetch_all(conn)
        .await?;
    Ok(rows
        .into_iter()
        .map(|row| Carried {
            checkpoint_id: row.checkpoint_id,
            project: row.project,
            version: row.version,
            findings: row.findings.map(|json| json.0).unwrap_or_default(),
        })
        .collect())
}

pub async fn instruction_files(
    conn: &mut PgConnection,
    project: i64,
) -> Result<Vec<InstructionFile>, PersistError> {
    Ok(sqlx::query_as(include_str!("files.sql"))
        .bind(project)
        .fetch_all(conn)
        .await?)
}

impl LessonsDb<'_> {
    pub async fn claim_project_review(
        self,
        executor: Executor,
    ) -> Result<Option<ReviewClaim>, PersistError> {
        crate::metrics::time_db("claim_project_review", async move {
            Ok(sqlx::query_as(include_str!("claim.sql"))
                .bind(executor.machine)
                .bind(executor.boot_id)
                .bind(MIN_WAITING)
                .fetch_optional(&self.pool)
                .await?)
        })
        .await
    }
}
