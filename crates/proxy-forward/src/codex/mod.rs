pub(crate) mod client_pid;

use std::convert::Infallible;
use std::sync::Arc;

use http::{Request, Response};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::OnceCell;

use crate::error::ForwardError;
use crate::mitm::MitmContext;
use crate::route::{self, ResponseBody};
use client_pid::SocketEnds;

struct Connection {
    ctx: MitmContext,
    ends: Option<SocketEnds>,
    client_pid: OnceCell<Option<i32>>,
}

impl Connection {
    async fn answer(&self, req: Request<Incoming>) -> Response<ResponseBody> {
        let client_pid = self.client_pid(client_pid::session_started_ms(req.headers()));
        route::dispatch_codex(req, &self.ctx.dispatch_ctx(), client_pid).await
    }

    async fn client_pid(&self, session_started_ms: Option<u64>) -> Option<i32> {
        let ends = self.ends?;
        *self
            .client_pid
            .get_or_init(|| client_pid::find(ends, session_started_ms))
            .await
    }
}

pub(crate) async fn serve<S>(
    client: S,
    ends: Option<SocketEnds>,
    ctx: MitmContext,
) -> Result<(), ForwardError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let stopping = ctx.stopping.clone();
    let connection = Arc::new(Connection {
        ctx,
        ends,
        client_pid: OnceCell::new(),
    });
    let service = service_fn(move |req| {
        let connection = Arc::clone(&connection);
        async move { Ok::<_, Infallible>(connection.answer(req).await) }
    });
    let mut serving =
        std::pin::pin!(http1::Builder::new().serve_connection(TokioIo::new(client), service));
    let served = tokio::select! {
        served = serving.as_mut() => served,
        () = stopping.cancelled() => {
            serving.as_mut().graceful_shutdown();
            serving.await
        }
    };
    if let Err(e) = served {
        tracing::debug!(error = %e, "Codex connection serve ended");
    }
    Ok(())
}

pub(crate) fn opens_lane(read: &[u8]) -> bool {
    let Some(end) = read.windows(2).position(|pair| pair == b"\r\n") else {
        return false;
    };
    let Ok(line) = std::str::from_utf8(&read[..end]) else {
        return false;
    };
    let mut parts = line.split_ascii_whitespace();
    let (Some(method), Some(target)) = (parts.next(), parts.next()) else {
        return false;
    };
    let path = target.split('?').next().unwrap_or_default();
    !method.eq_ignore_ascii_case("CONNECT") && (path == "/codex" || path.starts_with("/codex/"))
}

#[cfg(test)]
#[path = "lane_tests.rs"]
mod lane_tests;
