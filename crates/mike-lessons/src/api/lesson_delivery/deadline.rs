use std::time::Duration;

use axum::Json;
use axum::extract::{FromRequest, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use tokio::sync::Semaphore;
use tokio::time::{Instant, timeout_at};
use uuid::Uuid;

use super::timing::Trace;
use super::{CLIENT_ROUTE, ForPromptRequest, ForPromptResponse, Prepared, at_step, prepare};
use crate::lesson_cache::fit_cost::counted;
use crate::lesson_delivery::recipient;
use crate::llm::decisions::asked_for;
use crate::state::AppState;
use mike_base::session_state::client_model;

const SERVER_CAP: Duration = Duration::from_millis(500);
const RETURN_MARGIN_MS: i64 = 50;
const STEP_LESSONS: &str = "x-mike-tool-lessons";
static ADMISSION: Semaphore = Semaphore::const_new(16);

use mike_base::llm::decisions::ours::local::in_prompt;
pub use mike_base::llm::decisions::ours::local::prompt_trace;

fn budget(deadline_ms: Option<i64>, now_ms: i64) -> Duration {
    let Some(deadline) = deadline_ms else {
        return SERVER_CAP;
    };
    let left = deadline
        .saturating_sub(now_ms)
        .saturating_sub(RETURN_MARGIN_MS);
    Duration::from_millis(u64::try_from(left).unwrap_or_default()).min(SERVER_CAP)
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name)?.to_str().ok()
}

pub(super) fn empty() -> ForPromptResponse {
    ForPromptResponse {
        arm: CLIENT_ROUTE,
        lessons: Vec::new(),
        topic_catalog: None,
        memory_grammar: None,
        memory_topics: Vec::new(),
        memory_keeper: None,
        memory_keeper_hash: None,
    }
}

fn reply(mut response: Response, outcome: &'static str) -> Response {
    response
        .headers_mut()
        .insert("x-mike-outcome", HeaderValue::from_static(outcome));
    response
}

fn skip(trace: &mut Trace<'_>, why: &'static str) -> Response {
    trace.finish(why);
    reply(Json(empty()).into_response(), why)
}

pub async fn post_for_prompt(State(state): State<AppState>, request: Request) -> Response {
    serve(&state, request, &ADMISSION).await
}

async fn serve(state: &AppState, request: Request, admission: &Semaphore) -> Response {
    let headers = request.headers();
    let id = header(headers, "x-request-id")
        .and_then(|id| Uuid::parse_str(id).ok())
        .unwrap_or_else(Uuid::new_v4);
    let client = match header(headers, "x-mike-client") {
        Some("tether") => "tether",
        Some("mod") => "mod",
        _ => "unknown",
    };
    let absolute = headers.get("x-mike-deadline-ms").map(|v| {
        v.to_str()
            .ok()
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or_default()
    });
    let limit = budget(absolute, chrono::Utc::now().timestamp_millis());
    let deadline = Instant::now() + limit;
    let mut trace = Trace::new(state, id, client, limit);
    if limit.is_zero() {
        return skip(&mut trace, "deadline");
    }
    let Ok(_permit) = admission.try_acquire() else {
        return skip(&mut trace, "busy");
    };
    let cost = trace.fit_cost();
    let call = counted(cost, receive(state, (request, client), &mut trace));
    match timeout_at(deadline, in_prompt(id, deadline, call)).await {
        Ok(Ok((request, prepared, response))) if Instant::now() < deadline => {
            if !response.status().is_success() {
                trace.finish("error");
                return response;
            }
            trace.phase("apply");
            trace.selected(
                prepared.outcome.reason().code(),
                prepared.response.lessons.len(),
            );
            in_prompt(id, deadline, async {
                prepared.commit(state, &request, client == "tether");
            })
            .await;
            trace.finish("ok");
            reply(response, "ok")
        }
        Ok(Err(error)) => {
            trace.finish("invalid");
            error
        }
        _ => skip(&mut trace, "deadline"),
    }
}

async fn receive(
    state: &AppState,
    (request, client): (Request, &str),
    trace: &mut Trace<'_>,
) -> Result<(ForPromptRequest, Prepared, Response), Response> {
    trace.phase("decode");
    let Json(mut request) = Json::<ForPromptRequest>::from_request(request, state)
        .await
        .map_err(IntoResponse::into_response)?;
    let session =
        Uuid::parse_str(&request.session).map_err(|_| StatusCode::BAD_REQUEST.into_response())?;
    trace.session(session);
    let tools = request.tool_context.take();
    let key = request.session.clone();
    let model = recipient::of_client(&key, request.model.as_str(), tools.is_some());
    let Some(tools) = tools else {
        let prepare = Box::pin(prepare(state, session, &mut request, trace));
        let prepared = client_model::within(&key, model.as_deref(), prepare).await;
        trace.phase("encode");
        let response = Json(&prepared.response).into_response();
        return Ok((request, prepared, response));
    };
    let Some(step) = tools.step().filter(|_| client == "tether") else {
        return Err(Json(empty()).into_response());
    };
    let ended = (&step, tools.last_call());
    let asked_for = asked_for::after_tool(&request.session, tools.last_call());
    let prepare = Box::pin(at_step::prepare(state, session, &mut request, ended, trace));
    let prepare = client_model::within(&key, model.as_deref(), prepare);
    let prepared = asked_for::within(asked_for, prepare).await;
    trace.phase("encode");
    let mut response = Json(&prepared.response).into_response();
    response
        .headers_mut()
        .insert(STEP_LESSONS, HeaderValue::from_static("1"));
    Ok((request, prepared, response))
}

pub(crate) async fn for_prompt(
    state: &AppState,
    session: Uuid,
    mut request: ForPromptRequest,
) -> ForPromptResponse {
    let id = Uuid::new_v4();
    let deadline = Instant::now() + SERVER_CAP;
    let mut trace = Trace::new(state, id, "proxy", SERVER_CAP);
    trace.session(session);
    let Ok(_permit) = ADMISSION.try_acquire() else {
        trace.finish("busy");
        return empty();
    };
    let cost = trace.fit_cost();
    let call = counted(
        cost,
        Box::pin(prepare(state, session, &mut request, &mut trace)),
    );
    match timeout_at(deadline, in_prompt(id, deadline, call)).await {
        Ok(prepared) if Instant::now() < deadline => {
            trace.phase("apply");
            trace.selected(
                prepared.outcome.reason().code(),
                prepared.response.lessons.len(),
            );
            let response = in_prompt(id, deadline, async {
                prepared.commit(state, &request, false)
            })
            .await;
            trace.finish("ok");
            response
        }
        _ => {
            trace.finish("deadline");
            empty()
        }
    }
}

#[cfg(test)]
pub(super) async fn typed(
    State(state): State<AppState>,
    Json(request): Json<ForPromptRequest>,
) -> Result<Json<ForPromptResponse>, StatusCode> {
    let session = Uuid::parse_str(&request.session).map_err(|_| StatusCode::BAD_REQUEST)?;
    Ok(Json(for_prompt(&state, session, request).await))
}

#[cfg(test)]
#[path = "deadline_tests.rs"]
mod tests;
