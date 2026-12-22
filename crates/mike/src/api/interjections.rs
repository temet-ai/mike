use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use serde::Deserialize;
use serde_json::json;

use crate::session_state::Launcher;
use crate::session_state::interjection::PROGRAM_LAUNCHERS;
use crate::state::AppState;
use crate::steerer::correction_classifier::questions::KINDS;
use crate::store::persistence::dossier_repo::DossierPersist as _;
use crate::store::persistence::interjections::reads::InterjectionFilter;

const DEFAULT_LIMIT: i64 = 100;
const MAX_LIMIT: i64 = 500;
const UNCLASSIFIED: &str = "unclassified";

#[derive(Debug, Default, Deserialize)]
pub(crate) struct ListQuery {
    since: Option<String>,
    until: Option<String>,
    launcher: Option<String>,
    issue: Option<String>,
    stage: Option<String>,
    role: Option<String>,
    kind: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct WeeklyQuery {
    since: Option<String>,
    until: Option<String>,
    launcher: Option<String>,
}

fn refuse(status: StatusCode, message: String) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

fn unavailable() -> Response {
    refuse(
        StatusCode::SERVICE_UNAVAILABLE,
        "persistence is disabled".to_owned(),
    )
}

fn failed(error: impl std::fmt::Display) -> Response {
    tracing::warn!(%error, "interjections read failed");
    refuse(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
}

fn instant(name: &str, given: Option<&str>) -> Result<Option<DateTime<Utc>>, String> {
    let Some(text) = given else {
        return Ok(None);
    };
    if let Ok(at) = DateTime::parse_from_rfc3339(text) {
        return Ok(Some(at.with_timezone(&Utc)));
    }
    NaiveDate::parse_from_str(text, "%Y-%m-%d")
        .map(|day| Some(day.and_time(NaiveTime::MIN).and_utc()))
        .map_err(|_| format!("{name} `{text}` is neither a date (2026-12-01) nor an RFC 3339 time"))
}

fn one_of(
    name: &str,
    given: Option<String>,
    allowed: &[&'static str],
) -> Result<Option<String>, String> {
    match given {
        Some(text) if !allowed.contains(&text.as_str()) => Err(format!(
            "{name} `{text}` is not one of: {}",
            allowed.join(", ")
        )),
        given => Ok(given),
    }
}

fn program(given: Option<String>) -> Result<Option<String>, String> {
    one_of("launcher", given, &PROGRAM_LAUNCHERS.map(Launcher::as_str))
}

fn kind(given: Option<String>) -> Result<Option<String>, String> {
    let mut allowed: Vec<&str> = KINDS.iter().map(|(code, _)| *code).collect();
    allowed.push(UNCLASSIFIED);
    one_of("kind", given, &allowed)
}

impl ListQuery {
    fn filter(self) -> Result<InterjectionFilter, String> {
        Ok(InterjectionFilter {
            since: instant("since", self.since.as_deref())?,
            until: instant("until", self.until.as_deref())?,
            launcher: program(self.launcher)?,
            issue: self.issue,
            stage: self.stage,
            role: self.role,
            kind: kind(self.kind)?,
        })
    }
}

impl WeeklyQuery {
    fn filter(self) -> Result<InterjectionFilter, String> {
        Ok(InterjectionFilter {
            since: instant("since", self.since.as_deref())?,
            until: instant("until", self.until.as_deref())?,
            launcher: program(self.launcher)?,
            ..InterjectionFilter::default()
        })
    }
}

pub(crate) async fn list_interjections(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    let offset = query.offset.unwrap_or(0).max(0);
    let filter = match query.filter() {
        Ok(filter) => filter,
        Err(message) => return refuse(StatusCode::BAD_REQUEST, message),
    };
    let Some(persist) = state.persist() else {
        return unavailable();
    };
    let mut rows = match persist
        .dossier()
        .list_interjections(&filter, limit + 1, offset)
        .await
    {
        Ok(rows) => rows,
        Err(error) => return failed(error),
    };
    let has_more = rows.len() as i64 > limit;
    rows.truncate(limit as usize);
    Json(json!({
        "interjections": rows,
        "has_more": has_more,
        "next_offset": has_more.then_some(offset + limit),
    }))
    .into_response()
}

pub(crate) async fn weekly_interjections(
    State(state): State<AppState>,
    Query(query): Query<WeeklyQuery>,
) -> Response {
    let filter = match query.filter() {
        Ok(filter) => filter,
        Err(message) => return refuse(StatusCode::BAD_REQUEST, message),
    };
    let Some(persist) = state.persist() else {
        return unavailable();
    };
    match persist
        .dossier()
        .weekly_interjections(filter.since, filter.until, filter.launcher.as_deref())
        .await
    {
        Ok(weeks) => Json(json!({ "weeks": weeks })).into_response(),
        Err(error) => failed(error),
    }
}

#[cfg(test)]
mod tests;
