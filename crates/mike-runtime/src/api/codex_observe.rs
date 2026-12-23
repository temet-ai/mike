use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use uuid::Uuid;

use crate::base_state::BaseState;
use crate::runtime::codex_observe::ingest::{self, IngestError, ObserveSource};

pub const SOURCE_HEADER: &str = "x-mike-codex-source";
pub const VERSION_HEADER: &str = "x-mike-codex-version";
pub const DELIVERY_HEADER: &str = "x-mike-delivery-id";
const DEFAULT_SOURCE: &str = "unlabelled";
fn header_text(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty() && !value.contains('\0'))
        .map(str::to_owned)
}

fn source(headers: &HeaderMap) -> Result<ObserveSource, String> {
    let spawn_session = header_text(headers, "x-mike-codex-spawn-session")
        .map(|value| {
            Uuid::parse_str(&value)
                .ok()
                .filter(|id| !id.is_nil())
                .ok_or_else(|| "x-mike-codex-spawn-session must be a non-nil UUID".to_string())
        })
        .transpose()?;
    Ok(ObserveSource {
        label: header_text(headers, SOURCE_HEADER).unwrap_or_else(|| DEFAULT_SOURCE.to_owned()),
        codex_version: header_text(headers, VERSION_HEADER),
        hook_boundary: header_text(headers, "x-mike-codex-control").as_deref()
            == Some("hook_boundary"),
        codex_home: header_text(headers, "x-mike-codex-home"),
        spawn_session,
    })
}

fn delivery_id(headers: &HeaderMap) -> Result<Uuid, String> {
    match header_text(headers, DELIVERY_HEADER) {
        None => Ok(Uuid::new_v4()),
        Some(text) => Uuid::parse_str(&text)
            .ok()
            .filter(|id| !id.is_nil())
            .ok_or_else(|| format!("{DELIVERY_HEADER} {text:?} is not a non-nil UUID")),
    }
}

fn answer(result: Result<ingest::IngestReport, IngestError>) -> Response {
    match result {
        Ok(report) => Json(report).into_response(),
        Err(IngestError::BadInput(message)) => (StatusCode::BAD_REQUEST, message).into_response(),
        Err(IngestError::Store(message)) => {
            tracing::warn!(error = %message, "codex observe ingest failed");
            (StatusCode::INTERNAL_SERVER_ERROR, message).into_response()
        }
    }
}

pub async fn post_hook(
    State(state): State<BaseState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(persist) = state.persist() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "persistence is disabled").into_response();
    };
    let delivery = match delivery_id(&headers) {
        Ok(id) => id,
        Err(message) => return (StatusCode::BAD_REQUEST, message).into_response(),
    };
    let source = match source(&headers) {
        Ok(source) => source,
        Err(message) => return (StatusCode::BAD_REQUEST, message).into_response(),
    };
    answer(ingest::ingest_hook(persist, &source, delivery, &body).await)
}

pub async fn post_otel(
    State(state): State<BaseState>,
    Path(signal): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(persist) = state.persist() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "persistence is disabled").into_response();
    };
    if !matches!(signal.as_str(), "logs" | "traces" | "metrics") {
        let message = format!("OTLP signal {signal:?} is not one of logs, traces, metrics");
        return (StatusCode::NOT_FOUND, message).into_response();
    }
    let content_type = header_text(&headers, header::CONTENT_TYPE.as_str()).unwrap_or_default();
    if content_type.contains("protobuf") {
        let message = format!(
            "content-type {content_type:?}: mike reads OTLP/JSON only; set protocol = \"json\" on the Codex otlp-http exporter"
        );
        return (StatusCode::UNSUPPORTED_MEDIA_TYPE, message).into_response();
    }
    let source = match source(&headers) {
        Ok(source) => source,
        Err(message) => return (StatusCode::BAD_REQUEST, message).into_response(),
    };
    answer(ingest::ingest_otel(persist, &source, &signal, &body).await)
}
