use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::decisions_moves::judge_of_turns;
use crate::api::eval::labels::spa_origin;
use crate::api::labels_kept::labels_are_kept;
use crate::decisions_view::{
    Conditions, Export, PointDetail, PointsReport, RecordDetail, RecordsPage, RetiredReport,
    answer_text, detail_of, load_point, load_points, load_retired, page,
};
use crate::llm::decisions::registry::{self, POINTS, Point, RETIRED};
use crate::llm::decisions::view::review::{Refused, Review, ReviewLine};
use crate::llm::decisions::view::{RecordFull, RecordsQuery, Show};
use crate::local_judge::LocalAnswerSettings;
use crate::parts::PartSettings as _;
use crate::point_evidence::blind::answers_were_shown;
use crate::state::AppState;
use crate::store::persistence::capture_retry::{WriteFailure, classify};
use crate::store::persistence::{ActiveDbTarget, PersistError, PersistHandle};

const WINDOWS: &[i64] = &[1, 7, 28];
const DEFAULT_DAYS: i64 = 7;
const DEFAULT_PAGE: i64 = 50;
const MAX_PAGE: i64 = 200;
const ONLY_LOCAL: &str = "mike runs on its local fallback database, because the shared one could not be reached when it started. What mike decided before is in the shared one, and cannot be shown now. Restart mike when that one can be reached again.";
const OUT_OF_REACH: &str = "mike cannot reach its database right now. Try again in a moment.";
const NO_DATABASE: &str = "persistence is disabled; decisions are not recorded";
const FITTED_MODELS: &str = "decision_labels.fitted_models";
const PAGE_ONLY: &str = "reviews are written on the Decisions page only";

#[derive(Debug)]
pub struct Refusal {
    status: StatusCode,
    body: Value,
}

impl Refusal {
    fn new(status: StatusCode, error: impl Into<String>) -> Self {
        Self {
            status,
            body: json!({ "error": error.into() }),
        }
    }
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        (self.status, Json(self.body)).into_response()
    }
}

impl From<PersistError> for Refusal {
    fn from(error: PersistError) -> Self {
        tracing::warn!(%error, "decisions page: a read or write failed");
        match classify(&error) {
            WriteFailure::Temporary(_) => Self::new(StatusCode::SERVICE_UNAVAILABLE, OUT_OF_REACH),
            _ => Self::new(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
        }
    }
}

type Answer<T> = Result<Json<T>, Refusal>;

#[derive(Debug, Clone, Default, Deserialize)]
pub struct WindowQuery {
    pub days: Option<i64>,
    pub point: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ListQuery {
    pub days: Option<i64>,
    #[serde(default)]
    pub show: Show,
    pub before: Option<i64>,
    pub limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct WithdrawQuery {
    pub question_key: String,
}

#[derive(Debug, Serialize)]
pub struct Reviews {
    pub reviews: Vec<ReviewLine>,
}

pub fn days_of(asked: Option<i64>) -> Result<i64, Refusal> {
    let days = asked.unwrap_or(DEFAULT_DAYS);
    if WINDOWS.contains(&days) {
        return Ok(days);
    }
    Err(Refusal::new(
        StatusCode::BAD_REQUEST,
        format!("days must be 1, 7 or 28, not {days}"),
    ))
}

pub fn registered(name: &str) -> Result<Point, Refusal> {
    if let Some(def) = registry::get(name) {
        return Ok(*def);
    }
    let mut refusal = Refusal::new(
        StatusCode::NOT_FOUND,
        format!("no decision point is called {name}"),
    );
    if RETIRED.contains(&name) {
        refusal.body = json!({ "error": format!("{name} is retired"), "retired": true });
    }
    Err(refusal)
}

fn unavailable(why: &'static str) -> Refusal {
    Refusal::new(StatusCode::SERVICE_UNAVAILABLE, why)
}

fn any_database(state: &AppState) -> Result<&PersistHandle, Refusal> {
    state.persist().ok_or_else(|| unavailable(NO_DATABASE))
}

fn database(state: &AppState) -> Result<&PersistHandle, Refusal> {
    let persist = any_database(state)?;
    match persist.active_target() {
        ActiveDbTarget::Remote => Ok(persist),
        ActiveDbTarget::LocalFallback => Err(unavailable(ONLY_LOCAL)),
    }
}

fn database_that_keeps_labels(state: &AppState) -> Result<&PersistHandle, Refusal> {
    let persist = any_database(state)?;
    labels_are_kept(persist).map_err(unavailable)?;
    Ok(persist)
}

fn fitted_models(state: &AppState) -> bool {
    let rows = &state.in_force.load().rows;
    rows.get(FITTED_MODELS)
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

async fn points_report(state: &AppState, days: i64) -> Result<PointsReport, Refusal> {
    let (toggles, settings) = (state.in_force.toggles(), state.in_force.settings());
    let conditions = Conditions {
        toggles: &toggles,
        settings: &settings,
        fitted_models: fitted_models(state),
        lesson_model_here: state.lesson_cache.load().relevance.fit_in_force(),
        now: Utc::now(),
        days,
    };
    Ok(load_points(database(state)?, &conditions).await?)
}

async fn point_detail(state: &AppState, def: Point, days: i64) -> Result<PointDetail, Refusal> {
    let (toggles, settings) = (state.in_force.toggles(), state.in_force.settings());
    let conditions = Conditions {
        toggles: &toggles,
        settings: &settings,
        fitted_models: fitted_models(state),
        lesson_model_here: state.lesson_cache.load().relevance.fit_in_force(),
        now: Utc::now(),
        days,
    };
    let local = LocalAnswerSettings::in_force(&state.in_force);
    let judge = judge_of_turns(&settings);
    Ok(load_point(database(state)?, &conditions, def, (&local, &judge)).await?)
}

pub async fn get_points(
    State(state): State<AppState>,
    Query(query): Query<WindowQuery>,
) -> Answer<PointsReport> {
    let days = days_of(query.days)?;
    points_report(&state, days).await.map(Json)
}

pub async fn get_point(
    State(state): State<AppState>,
    Path(point): Path<String>,
    Query(query): Query<WindowQuery>,
) -> Answer<PointDetail> {
    let (def, days) = (registered(&point)?, days_of(query.days)?);
    point_detail(&state, def, days).await.map(Json)
}

pub async fn get_records(
    State(state): State<AppState>,
    Path(point): Path<String>,
    Query(query): Query<ListQuery>,
) -> Answer<RecordsPage> {
    let (def, days) = (registered(&point)?, days_of(query.days)?);
    let limit = query.limit.unwrap_or(DEFAULT_PAGE).clamp(1, MAX_PAGE);
    let rows = crate::llm::decisions::store(database(&state)?)
        .records_of(RecordsQuery {
            point: def.point,
            since: Utc::now() - chrono::Duration::days(days),
            before: query.before,
            show: query.show,
            limit,
        })
        .await?;
    let shown: Vec<i64> = rows.iter().map(|row| row.id).collect();
    answers_were_shown(database(&state)?, &shown).await?;
    Ok(Json(page(rows, usize::try_from(limit).unwrap_or(0))))
}

async fn record_of(persist: &PersistHandle, id: i64) -> Result<RecordFull, Refusal> {
    let found = crate::llm::decisions::store(persist)
        .whole_record(id)
        .await?;
    found.ok_or_else(|| Refusal::new(StatusCode::NOT_FOUND, format!("no decision {id}")))
}

pub async fn get_record(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Answer<RecordDetail> {
    let persist = database(&state)?;
    let store = crate::llm::decisions::store(persist);
    let record = record_of(persist, id).await?;
    answers_were_shown(persist, &[id]).await?;
    let (trace, reviews) = tokio::try_join!(
        store.trace_of_record(id),
        store.reviews_of(&record.point, Some(id))
    )?;
    Ok(Json(detail_of(record, trace, reviews)))
}

pub async fn get_retired(State(state): State<AppState>) -> Answer<RetiredReport> {
    Ok(Json(load_retired(database(&state)?).await?))
}

pub async fn get_export(
    State(state): State<AppState>,
    Query(query): Query<WindowQuery>,
) -> Result<Response, Refusal> {
    let days = days_of(query.days)?;
    let wanted: Vec<Point> = match query.point.as_deref() {
        Some(name) => vec![registered(name)?],
        None => POINTS.to_vec(),
    };
    let report = points_report(&state, days).await?;
    let mut details = Vec::with_capacity(wanted.len());
    for def in &wanted {
        details.push(point_detail(&state, *def, days).await?);
    }
    let name = query.point.as_deref().unwrap_or("all");
    let file = format!("attachment; filename=\"mike-decisions-{name}-{days}d.json\"");
    let export = Export::of(&report, &details);
    Ok(([(header::CONTENT_DISPOSITION, file)], Json(export)).into_response())
}

fn answered(record: &RecordFull, question_key: &str) -> Value {
    let answers = record.answers.as_ref();
    let answer = answers.and_then(|a| a.get(question_key));
    let text = answer.and_then(answer_text);
    text.map_or(Value::Null, |(text, _)| Value::String(text))
}

pub async fn post_review(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Json(review): Json<Review>,
) -> Answer<Reviews> {
    let Some(origin) = spa_origin(&headers, &state) else {
        return Err(Refusal::new(StatusCode::FORBIDDEN, PAGE_ONLY));
    };
    let persist = database_that_keeps_labels(&state)?;
    let store = crate::llm::decisions::store(persist);
    let record = record_of(persist, id).await?;
    let via = json!({ "origin": origin.origin(), "request_id": origin.request_id() });
    let seen = answered(&record, &review.question_key);
    match store.review_decision(id, &review, &seen, &via).await? {
        Ok(_) => {}
        Err(refused @ Refused::NoRecord(_)) => {
            return Err(Refusal::new(StatusCode::NOT_FOUND, refused.to_string()));
        }
        Err(refused) => {
            return Err(Refusal::new(StatusCode::BAD_REQUEST, refused.to_string()));
        }
    }
    let reviews = store.reviews_of(&record.point, Some(id)).await?;
    Ok(Json(Reviews { reviews }))
}

pub async fn delete_review(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<WithdrawQuery>,
    headers: HeaderMap,
) -> Answer<Reviews> {
    if spa_origin(&headers, &state).is_none() {
        return Err(Refusal::new(StatusCode::FORBIDDEN, PAGE_ONLY));
    }
    let persist = database_that_keeps_labels(&state)?;
    let store = crate::llm::decisions::store(persist);
    let record = record_of(persist, id).await?;
    if !store
        .withdraw_review(&record.point, id, &query.question_key)
        .await?
    {
        return Err(Refusal::new(
            StatusCode::NOT_FOUND,
            format!("decision {id} has no review of {}", query.question_key),
        ));
    }
    let reviews = store.reviews_of(&record.point, Some(id)).await?;
    Ok(Json(Reviews { reviews }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_three_windows_are_taken() {
        assert_eq!(days_of(None).ok(), Some(7));
        assert_eq!(days_of(Some(28)).ok(), Some(28));
        let refused = days_of(Some(400)).err().map(|r| r.status);
        assert_eq!(refused, Some(StatusCode::BAD_REQUEST));
    }

    #[test]
    fn a_retired_name_is_told_apart_from_an_unknown_one() {
        assert!(registered("lesson_supply").is_ok());
        let retired = registered("text_origin").err();
        assert_eq!(
            retired.map(|r| r.body["retired"].clone()),
            Some(json!(true))
        );
        let unknown = registered("no_such_point").err();
        assert!(unknown.is_some_and(|r| r.body.get("retired").is_none()));
    }
}
