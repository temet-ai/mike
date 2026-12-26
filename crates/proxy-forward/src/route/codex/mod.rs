mod path;

use bytes::Bytes;
use http::{HeaderMap, HeaderName, Method, Request, Response, StatusCode, Uri};
use hyper::body::Incoming;

use super::bypass::{self, BypassReason};
use super::legs::RoutedFailure;
use super::responses::{bad_gateway, with_body};
use super::upgrade::is_upgrade_request;
use super::{DispatchCtx, ResponseBody};
use crate::health::{HealthState, ProxyHealth};

const ROUTE_HEALTH_PATH: &str = "/codex/route-health";
const CAPTURE_UNAVAILABLE_HEADER: &str = "x-mike-capture-unavailable";
const MIKE_HEADER_PREFIX: &str = "x-mike-";
const CHATGPT_ACCOUNT_HEADER: &str = "chatgpt-account-id";
const REFUSED_WEBSOCKET: &str = "mike captures Codex Responses traffic over HTTP; the WebSocket transport is refused so Codex falls back to HTTP/SSE";

struct ModelApi {
    host: &'static str,
    base_path: &'static str,
}

const CHATGPT: ModelApi = ModelApi {
    host: "chatgpt.com",
    base_path: "/backend-api/codex",
};
const OPENAI: ModelApi = ModelApi {
    host: "api.openai.com",
    base_path: "/v1",
};

fn model_api(headers: &HeaderMap) -> &'static ModelApi {
    if headers.contains_key(CHATGPT_ACCOUNT_HEADER) {
        &CHATGPT
    } else {
        &OPENAI
    }
}

pub(crate) async fn dispatch(
    req: Request<Incoming>,
    ctx: &DispatchCtx<'_>,
    client_pid: impl Future<Output = Option<i32>>,
) -> Response<ResponseBody> {
    if is_upgrade_request(&req) {
        return with_body(
            StatusCode::UPGRADE_REQUIRED,
            "text/plain; charset=utf-8",
            REFUSED_WEBSOCKET,
        );
    }
    if req.method() == Method::GET && req.uri().path() == ROUTE_HEALTH_PATH {
        return route_health(ctx.health);
    }
    let buffered = match super::buffer_request(req, ctx.max_body_bytes).await {
        Ok(buffered) => buffered,
        Err(refused) => return refused,
    };
    let api = model_api(buffered.headers());
    match direct_request(&buffered, api) {
        Ok(direct) => send(buffered, &direct, api, ctx, client_pid).await,
        Err(e) => {
            tracing::warn!(error = %e, "failed to build the direct Codex request");
            bad_gateway("failed to build direct request")
        }
    }
}

async fn send(
    buffered: Request<Bytes>,
    direct: &Request<Bytes>,
    api: &'static ModelApi,
    ctx: &DispatchCtx<'_>,
    client_pid: impl Future<Output = Option<i32>>,
) -> Response<ResponseBody> {
    let direct_ctx = DispatchCtx {
        intercept_host: api.host,
        ..*ctx
    };
    if !ctx.health.wait_up(ctx.cutover_grace).await {
        return bypass::send_direct_logged(direct, &direct_ctx, BypassReason::RoutedLegDown).await;
    }
    let routed = naming_client(buffered, client_pid).await;
    match super::send_routed_through_cutover(&routed, ctx).await {
        Ok(answer) if refused_before_upstream(&answer) => {
            bypass::send_direct_logged(direct, &direct_ctx, BypassReason::CaptureUnavailable).await
        }
        Ok(answer) => answer,
        Err(RoutedFailure::Replayable(msg)) => {
            super::retry_direct_after_replayable_failure(direct, &direct_ctx, &msg).await
        }
        Err(RoutedFailure::AfterSend(msg)) => super::mark_down_after_send_failure(ctx, &msg),
    }
}

fn route_health(health: &ProxyHealth) -> Response<ResponseBody> {
    let mike = match health.get() {
        HealthState::Up => "up",
        HealthState::Down => "down",
        HealthState::Unknown => "unknown",
    };
    with_body(
        StatusCode::OK,
        "application/json",
        serde_json::json!({ "lane": "codex", "mike": mike }).to_string(),
    )
}

fn refused_before_upstream(answer: &Response<ResponseBody>) -> bool {
    answer.status() == StatusCode::SERVICE_UNAVAILABLE
        && answer.headers().contains_key(CAPTURE_UNAVAILABLE_HEADER)
}

fn path_and_query(req: &Request<Bytes>) -> &str {
    req.uri()
        .path_and_query()
        .map_or(req.uri().path(), |sent| sent.as_str())
}

async fn naming_client(
    mut buffered: Request<Bytes>,
    client_pid: impl Future<Output = Option<i32>>,
) -> Request<Bytes> {
    if path::names_client(path_and_query(&buffered)) {
        return buffered;
    }
    let Some(pid) = client_pid.await else {
        return buffered;
    };
    let named = path::with_pid(path_and_query(&buffered), pid).and_then(|path| path.parse().ok());
    if let Some(uri) = named {
        *buffered.uri_mut() = uri;
    }
    buffered
}

fn direct_request(
    buffered: &Request<Bytes>,
    api: &ModelApi,
) -> Result<Request<Bytes>, http::uri::InvalidUri> {
    let upstream = path::upstream(path_and_query(buffered));
    let uri: Uri = format!("{}{upstream}", api.base_path).parse()?;
    let mut direct = buffered.clone();
    *direct.uri_mut() = uri;
    let for_mike: Vec<HeaderName> = direct
        .headers()
        .keys()
        .filter(|name| name.as_str().starts_with(MIKE_HEADER_PREFIX))
        .cloned()
        .collect();
    for name in for_mike {
        direct.headers_mut().remove(name);
    }
    Ok(direct)
}

#[cfg(test)]
#[path = "codex_tests.rs"]
mod codex_tests;
