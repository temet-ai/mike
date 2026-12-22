use chrono::{DateTime, Days, Duration, NaiveDate, NaiveTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::asks;
use crate::store::persistence::dossier_repo::DossierPersist as _;
use crate::store::persistence::finish_checks::{FoundRow, Span, WeekCount};
use crate::store::persistence::{PersistError, PersistHandle};

const DEFAULT_DAYS: i64 = 84;
const MAX_DAYS: i64 = 365;
const DEFAULT_PAGE: i64 = 20;
const MAX_PAGE: i64 = 100;
const DAYS_IN_WEEK: i64 = 7;

#[derive(Debug, Clone, Copy, Default, Deserialize)]
pub struct FinishChecksQuery {
    pub days: Option<i64>,
    pub project_id: Option<i64>,
    pub before: Option<i64>,
    pub limit: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Week {
    pub week_start: NaiveDate,
    pub checks: i64,
    pub finds: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Project {
    pub project_id: i64,
    pub project_path: String,
    pub checks: i64,
    pub finds: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Find {
    pub turn_id: i64,
    pub session_id: Uuid,
    pub session_title: Option<String>,
    pub project_id: i64,
    pub project_path: String,
    pub at: DateTime<Utc>,
    pub asks: String,
    pub missing: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FinishChecks {
    pub days: i64,
    pub since: DateTime<Utc>,
    pub until: DateTime<Utc>,
    pub checks: i64,
    pub finds: i64,
    pub weeks: Vec<Week>,
    pub projects: Vec<Project>,
    pub found: Vec<Find>,
    pub next_before: Option<i64>,
}

fn end_of_today(now: DateTime<Utc>) -> DateTime<Utc> {
    let today = now.date_naive();
    today
        .checked_add_days(Days::new(1))
        .unwrap_or(today)
        .and_time(NaiveTime::MIN)
        .and_utc()
}

fn by_week(rows: &[WeekCount], until: DateTime<Utc>, days: i64) -> Vec<Week> {
    let oldest = (days + DAYS_IN_WEEK - 1) / DAYS_IN_WEEK - 1;
    (0..=oldest)
        .rev()
        .map(|weeks_ago| {
            let reach = (DAYS_IN_WEEK * (weeks_ago + 1)).min(days);
            let of_week = || rows.iter().filter(move |row| row.weeks_ago == weeks_ago);
            Week {
                week_start: (until - Duration::days(reach)).date_naive(),
                checks: of_week().map(|row| row.checks).sum(),
                finds: of_week().map(|row| row.finds).sum(),
            }
        })
        .collect()
}

fn by_project(rows: &[WeekCount]) -> Vec<Project> {
    let mut projects: Vec<Project> = rows
        .chunk_by(|a, b| a.project_id == b.project_id)
        .map(|of_project| Project {
            project_id: of_project[0].project_id,
            project_path: of_project[0].project_path.clone(),
            checks: of_project.iter().map(|row| row.checks).sum(),
            finds: of_project.iter().map(|row| row.finds).sum(),
        })
        .collect();
    projects.sort_by(|a, b| {
        b.finds
            .cmp(&a.finds)
            .then(b.checks.cmp(&a.checks))
            .then(a.project_id.cmp(&b.project_id))
    });
    projects
}

impl From<FoundRow> for Find {
    fn from(row: FoundRow) -> Self {
        Self {
            turn_id: row.turn_id,
            session_id: row.session_id,
            session_title: row.session_title,
            project_id: row.project_id,
            project_path: row.project_path,
            at: row.at,
            asks: asks(&row.opening).unwrap_or(&row.opening).to_owned(),
            missing: row.missing,
        }
    }
}

fn page(mut rows: Vec<FoundRow>, limit: i64) -> (Vec<Find>, Option<i64>) {
    let wanted = usize::try_from(limit).unwrap_or(usize::MAX);
    let more = rows.len() > wanted;
    rows.truncate(wanted);
    let next = rows.last().filter(|_| more).map(|row| row.turn_id);
    (rows.into_iter().map(Find::from).collect(), next)
}

pub async fn load(
    persist: &PersistHandle,
    query: FinishChecksQuery,
    now: DateTime<Utc>,
) -> Result<FinishChecks, PersistError> {
    let days = query.days.unwrap_or(DEFAULT_DAYS).clamp(1, MAX_DAYS);
    let limit = query.limit.unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE);
    let until = end_of_today(now);
    let span = Span {
        since: until - Duration::days(days),
        until,
        project_id: query.project_id,
    };
    let counts = persist.dossier().count_finish_checks(span).await?;
    let rows = persist
        .dossier()
        .list_finish_finds(span, query.before, limit + 1)
        .await?;
    let (found, next_before) = page(rows, limit);
    Ok(FinishChecks {
        days,
        since: span.since,
        until,
        checks: counts.iter().map(|row| row.checks).sum(),
        finds: counts.iter().map(|row| row.finds).sum(),
        weeks: by_week(&counts, until, days),
        projects: by_project(&counts),
        found,
        next_before,
    })
}

#[cfg(test)]
#[path = "report_tests.rs"]
mod tests;
