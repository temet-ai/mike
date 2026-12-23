use axum::body::Body;
use axum::http::HeaderMap;
use axum::response::Response;
use bytes::Bytes;
use tokio::sync::mpsc;

use crate::error::ProxyError;
use crate::feature_toggles::ResolvedToggles;
use crate::injected_replay::attempts::AwaitedAnswer;
use crate::state::AppState;
use crate::store::models::{ProxyEvent, RequestId, RequestStatus};

use super::ResponseCtx;

pub async fn forward_streaming(ctx: ResponseCtx) -> Result<Response, ProxyError> {
    let ResponseCtx {
        state,
        request_id,
        status,
        stored_resp_headers,
        upstream_request_id,
        session_toggles,
        upstream_resp,
        upstream_url,
        forwarded_headers_for_correction,
        upstream_body_for_correction,
        session_id,
        in_flight_guard,
        handler_start,
        streaming_model,
        resp_headers,
        awaited_answer,
        ..
    } = ctx;

    mark_streaming_started_in_store(
        &state,
        request_id,
        status,
        stored_resp_headers,
        upstream_request_id,
    )
    .await;

    let weasel_armed =
        crate::weasel_intercept::evidence::weasel_armed(&session_toggles, &session_id)
            && !server_holds_the_answer(&upstream_body_for_correction, &session_id, request_id);
    if !weasel_armed && crate::weasel_intercept::evidence::guarded_by_client(&session_id) {
        tracing::info!(
            session_id = %session_id,
            request_id = %request_id,
            reason_code = "weasel_served_by_client",
            "weasel intercept stands aside: the session's client guards the stream"
        );
    }
    let body = if weasel_armed {
        spawn_intercepted_stream(InterceptedStreamSetup {
            state: &state,
            request_id,
            upstream_resp,
            session_toggles: &session_toggles,
            upstream_url,
            forwarded_headers_for_correction,
            upstream_body_for_correction,
            session_id,
            awaited_answer,
        })
    } else {
        spawn_plain_tee(&state, request_id, upstream_resp, awaited_answer)
    };
    in_flight_guard.forget();

    let ttfb_ms = handler_start.elapsed().as_millis() as u64;
    broadcast_streaming_started(&state, request_id, status, ttfb_ms, streaming_model);

    build_streaming_response(status, &resp_headers, body, weasel_armed)
}

fn server_holds_the_answer(sent_body: &[u8], session_id: &str, request_id: RequestId) -> bool {
    let carries_thread = crate::store::models::ThreadLink::from_body(sent_body).is_some();
    if carries_thread {
        tracing::info!(
            session_id = %session_id,
            request_id = %request_id,
            reason_code = "weasel_thread_request",
            "weasel intercept stands aside: the server keeps this request's answer as thread history"
        );
    }
    carries_thread
}

async fn mark_streaming_started_in_store(
    state: &AppState,
    request_id: RequestId,
    status: reqwest::StatusCode,
    stored_resp_headers: Vec<(String, String)>,
    upstream_request_id: Option<String>,
) {
    let mut store = state.store.write().await;
    store.update(&request_id, |req| {
        req.status = RequestStatus::Streaming;
        req.response_status = Some(status.as_u16());
        req.response_headers = Some(stored_resp_headers);
        if let Some(id) = upstream_request_id {
            req.upstream_request_id = Some(id);
        }
    });
}

struct InterceptedStreamSetup<'a> {
    state: &'a AppState,
    request_id: RequestId,
    upstream_resp: reqwest::Response,
    session_toggles: &'a ResolvedToggles,
    upstream_url: String,
    forwarded_headers_for_correction: HeaderMap,
    upstream_body_for_correction: Bytes,
    session_id: String,
    awaited_answer: Option<AwaitedAnswer>,
}

fn spawn_intercepted_stream(setup: InterceptedStreamSetup<'_>) -> Body {
    let InterceptedStreamSetup {
        state,
        request_id,
        upstream_resp,
        session_toggles,
        upstream_url,
        forwarded_headers_for_correction,
        upstream_body_for_correction,
        session_id,
        awaited_answer,
    } = setup;

    let (body_tx, body_rx) = mpsc::channel::<Result<Bytes, std::io::Error>>(32);
    let (parser_tx, parser_rx) = mpsc::channel::<Bytes>(64);
    let (store_event_tx, store_event_rx) = mpsc::channel(512);

    spawn_parser_keeping_reply(state, request_id, parser_rx, store_event_tx, awaited_answer);

    spawn_store_updater_for(state, request_id, store_event_rx);

    let weasel = session_toggles
        .features
        .get::<crate::features_settings::WeaselOverlay>();
    state
        .tracker
        .spawn(crate::weasel_intercept::run_gated_forwarder(
            upstream_resp,
            parser_tx,
            body_tx,
            crate::weasel_intercept::ForwarderCtx {
                state: state.clone(),
                upstream_url,
                forward_headers: forwarded_headers_for_correction,
                original_body: upstream_body_for_correction,
                forbidden_words: weasel.forbidden_words,
                correction_prompt: weasel.correction_prompt,
                original_request_id: request_id,
                session_id,
            },
        ));

    Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(body_rx))
}

fn spawn_plain_tee(
    state: &AppState,
    request_id: RequestId,
    upstream_resp: reqwest::Response,
    awaited_answer: Option<AwaitedAnswer>,
) -> Body {
    let (body, parser_rx) = crate::sse::tee::tee_sse_response(upstream_resp, &state.tracker);

    let (store_event_tx, store_event_rx) = mpsc::channel(512);

    spawn_parser_keeping_reply(state, request_id, parser_rx, store_event_tx, awaited_answer);

    spawn_store_updater_for(state, request_id, store_event_rx);
    body
}

fn spawn_parser_keeping_reply(
    state: &AppState,
    request_id: RequestId,
    parser_rx: mpsc::Receiver<Bytes>,
    store_event_tx: mpsc::Sender<ProxyEvent>,
    awaited_answer: Option<AwaitedAnswer>,
) {
    let (event_tx, store) = (state.event_tx.clone(), state.store.clone());
    crate::observability::spans::spawn_tracked(&state.tracker, async move {
        let reply = crate::sse::parser::run_parser_returning_reply(
            parser_rx,
            request_id,
            event_tx,
            store_event_tx,
        )
        .await;
        if let Some(reply) = reply {
            if let Some(answer) = awaited_answer {
                answer.streamed(&reply);
            }
            store.write().await.remember_reply(&reply);
        }
    });
}

fn spawn_store_updater_for(
    state: &AppState,
    request_id: RequestId,
    event_rx: mpsc::Receiver<ProxyEvent>,
) {
    crate::store::updater::spawn_store_updater(
        crate::store::updater::StoreUpdaterSpawnArgs {
            store: state.store.clone(),
            event_rx,
            request_id,
            in_flight: state.in_flight.clone(),
            persist: state.persist().cloned(),
            response_hook: state
                .lesson_hooks()
                .response_hook(&state.config(), Some(state.in_force.toggles().harvester)),
        },
        &state.tracker,
    );
}

fn broadcast_streaming_started(
    state: &AppState,
    request_id: RequestId,
    status: reqwest::StatusCode,
    ttfb_ms: u64,
    streaming_model: Option<String>,
) {
    let _ = state.event_tx.send(ProxyEvent::StreamingStarted {
        id: request_id,
        status: status.as_u16(),
        ttfb_ms,
        model: streaming_model,
    });

    tracing::debug!(
        request_id = %request_id,
        status = status.as_u16(),
        ttfb_ms = ttfb_ms,
        "streaming response started"
    );
}

fn build_streaming_response(
    status: reqwest::StatusCode,
    resp_headers: &HeaderMap,
    body: Body,
    body_may_be_replaced: bool,
) -> Result<Response, ProxyError> {
    let mut builder = Response::builder().status(status);
    for (name, value) in resp_headers.iter() {
        if body_may_be_replaced && name == axum::http::header::CONTENT_LENGTH {
            continue;
        }
        builder = builder.header(name, value);
    }
    builder
        .body(body)
        .map_err(|e| ProxyError::Internal(e.to_string()))
}
