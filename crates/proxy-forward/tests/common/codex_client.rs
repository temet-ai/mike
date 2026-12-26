use std::net::SocketAddr;

use anyhow::{Context, Result};
use bytes::Bytes;
use http::{Request, Response};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::client::conn::http1::{SendRequest, handshake};
use hyper_util::rt::TokioIo;
use tokio::net::TcpStream;

pub struct CodexClient {
    sender: SendRequest<Full<Bytes>>,
}

pub struct CodexRequest<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    pub body: &'static [u8],
}

impl CodexClient {
    pub async fn connect(sidecar: SocketAddr) -> Result<Self> {
        let stream = TcpStream::connect(sidecar).await.context("dial sidecar")?;
        let (sender, connection) = handshake(TokioIo::new(stream))
            .await
            .context("http1 handshake")?;
        tokio::spawn(connection);
        Ok(Self { sender })
    }

    pub async fn send(&mut self, request: CodexRequest<'_>) -> Result<Response<Incoming>> {
        let built = request
            .headers
            .iter()
            .fold(
                Request::builder()
                    .method(request.method)
                    .uri(request.path)
                    .header("host", "127.0.0.1:9987"),
                |built, (name, value)| built.header(*name, *value),
            )
            .body(Full::new(Bytes::from_static(request.body)))
            .context("build request")?;
        self.sender.ready().await.context("connection kept alive")?;
        self.sender
            .send_request(built)
            .await
            .context("send request")
    }

    pub async fn text(&mut self, request: CodexRequest<'_>) -> Result<(u16, String)> {
        let answer = self.send(request).await?;
        let status = answer.status().as_u16();
        let body = answer.into_body().collect().await?.to_bytes();
        Ok((status, String::from_utf8(body.to_vec())?))
    }
}
