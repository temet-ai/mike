use std::net::SocketAddr;
use std::sync::LazyLock;

use axum::Json;
use axum::body::Body;
use axum::extract::{ConnectInfo, Request};
use axum::http::{HeaderMap, HeaderName, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::json;

use crate::web_base::prompt_assistant::address;

const MOST_BYTES: usize = 1024 * 1024;
const SENT_ON: [HeaderName; 2] = [header::ACCEPT, header::CONTENT_TYPE];
const SENT_BACK: [HeaderName; 2] = [header::CACHE_CONTROL, header::CONTENT_TYPE];

static CLIENT: LazyLock<Result<reqwest::Client, reqwest::Error>> = LazyLock::new(|| {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
});

pub async fn forward(request: Request) -> Response {
    forward_to(address(), request).await
}

async fn forward_to(assistant: SocketAddr, request: Request) -> Response {
    if !from_this_machine(&request) {
        return failed(
            StatusCode::FORBIDDEN,
            "the prompt assistant answers only on the machine it runs on".to_owned(),
        );
    }
    let client = match &*CLIENT {
        Ok(client) => client,
        Err(error) => return failed(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()),
    };
    let (parts, body) = request.into_parts();
    let Ok(body) = axum::body::to_bytes(body, MOST_BYTES).await else {
        return failed(
            StatusCode::PAYLOAD_TOO_LARGE,
            format!("the request is larger than {MOST_BYTES} bytes or broke off"),
        );
    };
    let answer = client
        .request(
            parts.method,
            format!("http://{assistant}{}", parts.uri.path()),
        )
        .headers(only(&SENT_ON, &parts.headers))
        .body(body)
        .send()
        .await;
    match answer {
        Ok(answer) => (
            answer.status(),
            only(&SENT_BACK, answer.headers()),
            Body::from_stream(answer.bytes_stream()),
        )
            .into_response(),
        Err(error) => {
            tracing::warn!(%assistant, %error, "the prompt assistant did not answer");
            failed(
                StatusCode::BAD_GATEWAY,
                format!("the prompt assistant does not answer at {assistant}; is it running?"),
            )
        }
    }
}

fn from_this_machine(request: &Request) -> bool {
    request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .is_some_and(|ConnectInfo(peer)| peer.ip().to_canonical().is_loopback())
}

fn only(names: &[HeaderName], from: &HeaderMap) -> HeaderMap {
    names
        .iter()
        .filter_map(|name| Some((name.clone(), from.get(name)?.clone())))
        .collect()
}

fn failed(status: StatusCode, error: String) -> Response {
    (status, Json(json!({ "error": error }))).into_response()
}

#[cfg(test)]
#[path = "prompt_assistant_tests.rs"]
mod tests;
