use std::convert::Infallible;
use std::net::SocketAddr;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{ConnectInfo, Request};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use futures::StreamExt as _;
use tokio::sync::Notify;

use super::{MOST_BYTES, forward_to};

const CHAT: &str = "/api/assistant/conversations/0b7e/messages";

async fn assistant(app: Router) -> anyhow::Result<SocketAddr> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    tokio::spawn(async move { axum::serve(listener, app).await });
    Ok(address)
}

fn asked(peer: Option<&str>, method: &str, path: &str, body: Body) -> anyhow::Result<Request> {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "127.0.0.1:9990")
        .header("origin", "http://127.0.0.1:9990")
        .header("cookie", "session=secret")
        .header("authorization", "Bearer secret")
        .header("content-type", "application/json")
        .header("accept", "text/event-stream")
        .body(body)?;
    if let Some(peer) = peer {
        request
            .extensions_mut()
            .insert(ConnectInfo(peer.parse::<SocketAddr>()?));
    }
    Ok(request)
}

async fn text(response: Response) -> anyhow::Result<String> {
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await?;
    Ok(String::from_utf8(bytes.to_vec())?)
}

async fn echo(uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let names: Vec<&str> = headers.keys().map(|name| name.as_str()).collect();
    let said = format!("{uri} {names:?} {}", String::from_utf8_lossy(&body));
    (
        StatusCode::CREATED,
        [("content-type", "text/plain"), ("set-cookie", "a=b")],
        said,
    )
        .into_response()
}

#[tokio::test]
async fn a_request_reaches_the_assistant_without_credentials() -> anyhow::Result<()> {
    let address = assistant(Router::new().fallback(any(echo))).await?;
    for peer in ["127.0.0.1:5000", "[::1]:5000", "[::ffff:127.0.0.1]:5000"] {
        let request = asked(Some(peer), "POST", CHAT, Body::from("hello"))?;
        let answer = forward_to(address, request).await;
        assert_eq!(answer.status(), StatusCode::CREATED, "{peer}");
        assert_eq!(answer.headers()["content-type"], "text/plain");
        assert!(!answer.headers().contains_key("set-cookie"));
        let said = text(answer).await?;
        assert!(said.starts_with(CHAT) && said.ends_with("hello"), "{said}");
        for kept_back in ["cookie", "authorization", "origin"] {
            assert!(!said.contains(kept_back), "{kept_back}: {said}");
        }
    }
    Ok(())
}

#[tokio::test]
async fn another_machine_is_refused_and_so_is_an_unknown_caller() -> anyhow::Result<()> {
    let address = assistant(Router::new().fallback(any(echo))).await?;
    for peer in [Some("192.168.1.7:5000"), Some("[2001:db8::1]:5000"), None] {
        let request = asked(peer, "GET", "/api/assistant/health", Body::empty())?;
        let answer = forward_to(address, request).await;
        assert_eq!(answer.status(), StatusCode::FORBIDDEN, "{peer:?}");
    }
    Ok(())
}

#[tokio::test]
async fn the_answer_streams_before_it_is_complete() -> anyhow::Result<()> {
    static SECOND_PART: Notify = Notify::const_new();
    let app = Router::new().fallback(any(|| async {
        let parts = futures::stream::once(async { Ok::<_, Infallible>("event: one\n\n") }).chain(
            futures::stream::once(async {
                SECOND_PART.notified().await;
                Ok("event: two\n\n")
            }),
        );
        (
            [("content-type", "text/event-stream")],
            Body::from_stream(parts),
        )
    }));
    let request = asked(Some("127.0.0.1:5000"), "POST", CHAT, Body::empty())?;
    let answer = forward_to(assistant(app).await?, request).await;
    assert_eq!(answer.headers()["content-type"], "text/event-stream");
    let mut body = answer.into_body().into_data_stream();
    assert_eq!(
        body.next().await.transpose()?.as_deref(),
        Some(&b"event: one\n\n"[..])
    );
    SECOND_PART.notify_one();
    assert_eq!(
        body.next().await.transpose()?.as_deref(),
        Some(&b"event: two\n\n"[..])
    );
    Ok(())
}

#[tokio::test]
async fn a_stopped_assistant_and_a_too_large_request_are_said_plainly() -> anyhow::Result<()> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let nobody = listener.local_addr()?;
    drop(listener);
    for (bytes, status, says) in [
        (0, StatusCode::BAD_GATEWAY, "is it running?"),
        (MOST_BYTES + 1, StatusCode::PAYLOAD_TOO_LARGE, "larger than"),
    ] {
        let request = asked(
            Some("127.0.0.1:1"),
            "POST",
            CHAT,
            Body::from(vec![b'a'; bytes]),
        )?;
        let answer = forward_to(nobody, request).await;
        assert_eq!(answer.status(), status);
        assert!(text(answer).await?.contains(says));
    }
    Ok(())
}
