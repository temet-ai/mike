use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use chrono::Utc;
use futures::StreamExt;
use mike_codex::responses::ResponsesSummary;
use tokio::io::AsyncReadExt;
use uuid::Uuid;

use super::record::{ExchangeRecord, ExchangeStatus, Finished, manifest, spawn_finish};
use super::request_body::RequestBody;
use super::spool::{BodyFile, BodyWriter, Spool};
use super::tee::Tee;
use super::{ROUTE_PREFIX, ResponsesState, correlate, headers};
use crate::extract::headers::{filter_request_headers, filter_response_headers};

const CAPTURE_UNAVAILABLE_HEADER: &str = "x-mike-capture-unavailable";
const REFUSED_WEBSOCKET: &str = "mike captures Codex Responses traffic over HTTP; the WebSocket transport is refused so Codex falls back to HTTP/SSE";

pub async fn handle(State(state): State<ResponsesState>, request: Request) -> Response {
    super::recovery::maybe_start(&state);
    let (parts, body) = request.into_parts();
    let (mut record, request_writer, response_writer) = match prepare(&state, &parts).await {
        Ok(prepared) => prepared,
        Err(error) => {
            discard(body).await;
            return capture_unavailable(&error);
        }
    };
    let request = RequestBody::new(body.into_data_stream().boxed(), request_writer);
    super::record::prepare_identity(&state, &mut record).await;
    if let Err(error) = record.spool.write_manifest(&manifest(&record, None)).await {
        drop(request);
        return failure(
            state,
            record,
            response_writer,
            format!("capture identity manifest failed: {error}"),
        );
    }
    if headers::is_websocket_upgrade(&parts.headers) {
        return refuse_websocket(state, record, request, response_writer).await;
    }
    if let Err(error) = stage_request(&record, request).await {
        return failure(state, record, response_writer, error);
    }
    let (completed, outcome) = tokio::sync::oneshot::channel();
    let tasks = state.tasks.clone();
    tasks.spawn(async move {
        let response = forward_staged(state, record, parts, response_writer).await;
        let _ = completed.send(response);
    });
    outcome
        .await
        .unwrap_or_else(|error| forwarding_lost(&error.to_string()))
}

async fn discard(body: Body) {
    let mut unread = body.into_data_stream();
    while let Some(Ok(_)) = unread.next().await {}
}

async fn forward_staged(
    state: ResponsesState,
    mut record: ExchangeRecord,
    parts: axum::http::request::Parts,
    response_writer: BodyWriter,
) -> Response {
    if let Err(error) = super::injection::prepare(&state, &mut record).await {
        return failure(state, record, response_writer, error);
    }
    if let Err(error) = super::record::pre_forward(&state, &mut record).await {
        return failure(
            state,
            record,
            response_writer,
            format!("sent capture failed: {error}"),
        );
    }
    let path = if sent_changed(&record) {
        record.spool.directory.join("sent")
    } else {
        record.request_body.path.clone()
    };
    let body = match forwarded_body(&path).await {
        Ok(body) => body,
        Err(error) => return failure(state, record, response_writer, error.to_string()),
    };
    forward(
        state,
        record,
        parts.method,
        &parts.headers,
        body,
        response_writer,
    )
    .await
}

fn capture_unavailable(error: &str) -> Response {
    tracing::error!(error, "Codex request could not enter capture");
    let mut response = plain(
        StatusCode::SERVICE_UNAVAILABLE,
        &format!("Codex capture unavailable: {error}"),
    );
    response
        .headers_mut()
        .insert(CAPTURE_UNAVAILABLE_HEADER, HeaderValue::from_static("1"));
    response
}

fn forwarding_lost(error: &str) -> Response {
    tracing::error!(error, "Codex request was lost while it was forwarded");
    plain(
        StatusCode::SERVICE_UNAVAILABLE,
        &format!("Codex forwarding stopped: {error}"),
    )
}

async fn stage_request(record: &ExchangeRecord, request: RequestBody) -> Result<(), String> {
    receive_request(request)
        .await
        .map_err(|error| format!("request capture failed: {error}"))?;
    record
        .request_body
        .wait()
        .await
        .map_err(|error| format!("request capture failed: {error}"))
}

async fn receive_request(mut request: RequestBody) -> Result<(), axum::Error> {
    while let Some(chunk) = request.next().await {
        chunk?;
    }
    Ok(())
}

async fn forwarded_body(path: &std::path::Path) -> Result<reqwest::Body, std::io::Error> {
    let file = tokio::fs::File::open(path).await?;
    let stream = futures::stream::try_unfold(file, |mut file| async move {
        let mut bytes = vec![0; mike_codex::capture::MAX_CHUNK_BYTES];
        let read = file.read(&mut bytes).await?;
        bytes.truncate(read);
        Ok::<_, std::io::Error>((read > 0).then(|| (bytes::Bytes::from(bytes), file)))
    });
    Ok(reqwest::Body::wrap_stream(stream))
}

async fn prepare(
    state: &ResponsesState,
    parts: &axum::http::request::Parts,
) -> Result<(ExchangeRecord, BodyWriter, BodyWriter), String> {
    let path = parts.uri.path_and_query().map_or_else(
        || parts.uri.path().to_string(),
        |pq| pq.as_str().to_string(),
    );
    let route = route_path(&path)?;
    super::super::chat_activity(&state.toggles, &parts.method, parts.uri.path());
    let (launch_session, launcher_pid) = (route.launch, route.launcher_pid);
    let expected = parts
        .headers
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse().ok());
    let root = state
        .capture_root
        .as_deref()
        .ok_or("capture directory is unavailable")?;
    let spool = Spool::create(root)
        .await
        .map_err(|error| error.to_string())?;
    let (request_body, request_writer) = BodyFile::start(&spool, "request", expected, &state.tasks)
        .await
        .map_err(|error| error.to_string())?;
    let (response_body, response_writer) = BodyFile::start(&spool, "response", None, &state.tasks)
        .await
        .map_err(|error| error.to_string())?;
    let auth_route = headers::auth_route(&parts.headers);
    let mut correlation = correlate(&parts.headers, &[]);
    correlation.session_uuid = None;
    let record = ExchangeRecord {
        correlation,
        auth_route,
        websocket_refused: false,
        method: parts.method.as_str().to_string(),
        upstream_url: upstream_url(state.upstreams.base_for(auth_route), &path),
        path,
        request_headers: headers::captured(&parts.headers),
        forwarded_headers: serde_json::Value::Array(Vec::new()),
        request_body,
        response_body,
        request_body_encoding: headers::text(&parts.headers, "content-encoding"),
        model: None,
        response_status: None,
        response_headers: None,
        response_is_event_stream: false,
        upstream_request_id: None,
        created_at: Utc::now(),
        codex_home: headers::text(&parts.headers, "x-mike-codex-home")
            .filter(|home| home.len() <= 4096)
            .map(Into::into),
        launch_session,
        launcher_pid,
        spool,
        injection: None,
        given: None,
        progress: None,
    };
    record
        .spool
        .write_manifest(&manifest(&record, None))
        .await?;
    Ok((record, request_writer, response_writer))
}

#[derive(Default)]
struct RoutePath<'a> {
    launch: Option<Uuid>,
    launcher_pid: Option<i32>,
    upstream: &'a str,
}

fn route_path(path: &str) -> Result<RoutePath<'_>, String> {
    let rest = path.strip_prefix(ROUTE_PREFIX).unwrap_or(path);
    let mut route = RoutePath {
        upstream: rest,
        ..Default::default()
    };
    if let Some(launch) = rest.strip_prefix("/launch/") {
        let (id, upstream) = leading_segment(launch)?;
        route.launch = Some(Uuid::parse_str(id).map_err(|_| "invalid Codex launch session ID")?);
        route.upstream = upstream;
    } else if let Some(launcher) = rest.strip_prefix("/pid/") {
        let (pid, upstream) = leading_segment(launcher)?;
        route.launcher_pid = Some(positive_pid(pid).ok_or("invalid Codex launcher pid")?);
        route.upstream = upstream;
    } else {
        return Ok(route);
    }
    if route.upstream.starts_with("/launch/") || route.upstream.starts_with("/pid/") {
        return Err("a Codex route names one launch or one launcher pid, not both".into());
    }
    Ok(route)
}

fn leading_segment(rest: &str) -> Result<(&str, &str), String> {
    let end = rest
        .find('/')
        .ok_or("Codex launch and pid routes need an upstream path")?;
    Ok(rest.split_at(end))
}

fn positive_pid(text: &str) -> Option<i32> {
    text.parse().ok().filter(|pid| *pid > 0)
}

pub fn upstream_url(base: &str, path_and_query: &str) -> String {
    let rest = route_path(path_and_query)
        .map(|route| route.upstream)
        .unwrap_or(path_and_query);
    format!("{}{}", base.trim_end_matches('/'), rest)
}

async fn refuse_websocket(
    state: ResponsesState,
    mut record: ExchangeRecord,
    mut request: RequestBody,
    mut writer: BodyWriter,
) -> Response {
    while let Some(chunk) = request.next().await {
        if let Err(error) = chunk {
            return failure(
                state,
                record,
                writer,
                format!("request capture failed: {error}"),
            );
        }
    }
    record.websocket_refused = true;
    record.response_status = Some(StatusCode::UPGRADE_REQUIRED.as_u16());
    record.response_headers = Some(serde_json::json!([[
        "content-type",
        "text/plain; charset=utf-8"
    ]]));
    if let Err(error) = writer.submit(bytes::Bytes::from_static(REFUSED_WEBSOCKET.as_bytes())) {
        return failure(
            state,
            record,
            writer,
            format!("response capture failed: {error}"),
        );
    }
    let written = futures::future::poll_fn(|cx| writer.poll_written(cx)).await;
    if let Some(Err(error)) = written {
        return failure(
            state,
            record,
            writer,
            format!("response capture failed: {error}"),
        );
    }
    writer.finish(true);
    spawn_finish(
        state,
        record,
        Finished {
            status: ExchangeStatus::Refused,
            summary: ResponsesSummary::default(),
            error: Some(REFUSED_WEBSOCKET.into()),
            ended_at: Utc::now(),
        },
    );
    plain(StatusCode::UPGRADE_REQUIRED, REFUSED_WEBSOCKET)
}

fn upstream_host(url: &str) -> String {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|url| {
            url.host_str().map(|host| {
                url.port()
                    .map_or(host.to_string(), |port| format!("{host}:{port}"))
            })
        })
        .unwrap_or_default()
}

async fn forward(
    state: ResponsesState,
    mut record: ExchangeRecord,
    method: axum::http::Method,
    inbound: &HeaderMap,
    body: reqwest::Body,
    writer: BodyWriter,
) -> Response {
    let mut outbound = filter_request_headers(inbound, &upstream_host(&record.upstream_url));
    if sent_changed(&record) {
        for name in [
            "content-encoding",
            "content-length",
            "content-md5",
            "digest",
            "content-digest",
        ] {
            outbound.remove(name);
        }
    }
    record.forwarded_headers = headers::captured(&outbound);
    if let Err(error) = record.spool.write_manifest(&manifest(&record, None)).await {
        drop(body);
        return failure(
            state,
            record,
            writer,
            format!("capture manifest failed: {error}"),
        );
    }
    match state
        .client
        .request(method, &record.upstream_url)
        .headers(outbound)
        .body(body)
        .send()
        .await
    {
        Ok(upstream) => relay_response(state, record, upstream, writer).await,
        Err(error) => failure(
            state,
            record,
            writer,
            format!("upstream request failed: {error}"),
        ),
    }
}

fn failure(
    state: ResponsesState,
    record: ExchangeRecord,
    mut writer: BodyWriter,
    message: String,
) -> Response {
    writer.finish(false);
    spawn_finish(
        state,
        record,
        Finished {
            status: ExchangeStatus::Error,
            summary: ResponsesSummary::default(),
            error: Some(message.clone()),
            ended_at: Utc::now(),
        },
    );
    plain(StatusCode::BAD_GATEWAY, &message)
}

async fn relay_response(
    state: ResponsesState,
    mut record: ExchangeRecord,
    upstream: reqwest::Response,
    writer: BodyWriter,
) -> Response {
    let status = upstream.status();
    let response_headers = filter_response_headers(upstream.headers());
    record.response_status = Some(status.as_u16());
    record.response_headers = Some(headers::captured(upstream.headers()));
    record.upstream_request_id = headers::upstream_request_id(upstream.headers());
    record.response_is_event_stream = headers::text(upstream.headers(), "content-type")
        .is_some_and(|value| value.contains("text/event-stream"));
    if status.is_success() && sent_changed(&record) {
        if let Err(error) = super::record::accepted(&state, &mut record).await {
            tracing::error!(%error, capture = %record.spool.id, "Codex mail receipt awaits capture recovery");
        }
        super::injection::finish(&state, &mut record, true).await;
    } else {
        super::injection::finish(&state, &mut record, false).await;
    }
    if let Err(error) = record.spool.write_manifest(&manifest(&record, None)).await {
        return failure(
            state,
            record,
            writer,
            format!("capture manifest failed: {error}"),
        );
    }
    let expected = upstream.content_length();
    let tee = Tee::new(
        upstream.bytes_stream().boxed(),
        state,
        record,
        expected,
        writer,
    );
    let mut response = Response::new(Body::from_stream(tee));
    *response.status_mut() = status;
    *response.headers_mut() = response_headers;
    response
}

fn sent_changed(record: &ExchangeRecord) -> bool {
    record
        .progress
        .as_ref()
        .is_some_and(|progress| progress.sent_changed)
}

fn plain(status: StatusCode, message: &str) -> Response {
    let mut response = Response::new(Body::from(message.to_string()));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    response
}
